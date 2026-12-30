use crate::Feed;
use crate::model::{Identity, Snapshot, Sort, Task, bytes, rows};
use crossterm::cursor::{Hide, Show};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Cell, Clear, HighlightSpacing, Paragraph, Row, Sparkline, Table, TableState,
    Wrap,
};
use ratatui::{Frame, Terminal};
use std::collections::VecDeque;
use std::io::{self, stdout};
#[cfg(unix)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use wiz_base::size::size;

const BG: Color = Color::Rgb(15, 23, 38);
const PANEL: Color = Color::Rgb(24, 35, 54);
const SELECTED: Color = Color::Rgb(35, 63, 89);
const BORDER: Color = Color::Rgb(74, 94, 122);
const TEXT: Color = Color::Rgb(233, 241, 252);
const MUTED: Color = Color::Rgb(167, 185, 210);
const CYAN: Color = Color::Rgb(112, 224, 242);
const VIOLET: Color = Color::Rgb(198, 180, 255);
const AMBER: Color = Color::Rgb(255, 207, 123);
const RED: Color = Color::Rgb(255, 153, 163);
const HISTORY: usize = 60;

/// Set by a signal that asks TaskWiz to end, so that it can restore the terminal first.
#[cfg(unix)]
static STOP: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn request_stop(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
    // Input from a closed terminal can keep the event loop busy. SIGALRM then ends TaskWiz.
    unsafe { libc::alarm(1) };
}

#[cfg(unix)]
fn catch_stop_signals() {
    let handler = request_stop as extern "C" fn(libc::c_int) as *const () as libc::sighandler_t;
    for signal in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
        unsafe { libc::signal(signal, handler) };
    }
}

struct TerminalSession;

impl TerminalSession {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let session = Self;
        execute!(stdout(), EnterAlternateScreen, Hide)?;
        Ok(session)
    }

    fn restore() -> io::Result<()> {
        let raw_result = disable_raw_mode();
        let screen_result = execute!(stdout(), LeaveAlternateScreen);
        let cursor_result = execute!(stdout(), Show);
        raw_result.and(screen_result).and(cursor_result)
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        let _ = Self::restore();
    }
}

pub fn run() -> Result<(), String> {
    #[cfg(unix)]
    catch_stop_signals();
    let _session = TerminalSession::enter().map_err(|error| error.to_string())?;
    let mut terminal =
        Terminal::new(CrosstermBackend::new(stdout())).map_err(|error| error.to_string())?;
    event_loop(&mut terminal).map_err(|error| error.to_string())
}

fn event_loop(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> io::Result<()> {
    let mut app = App::new(crate::demo());
    let mut feed = Feed::new();
    let mut pending = None;
    let mut redraw = true;
    loop {
        #[cfg(unix)]
        if STOP.load(Ordering::Relaxed) {
            return Ok(());
        }
        if let Some(snapshot) = feed.latest() {
            pending = Some(snapshot);
        }
        if !app.paused
            && let Some(snapshot) = pending.take()
        {
            app.update(snapshot);
            redraw = true;
        }
        if redraw {
            terminal.draw(|frame| render(frame, &mut app))?;
            redraw = false;
        }
        if !event::poll(Duration::from_millis(100))? {
            continue;
        }
        match event::read()? {
            Event::Resize(_, _) => redraw = true,
            Event::Key(key) => {
                redraw = true;
                match app.key(key) {
                    Action::Continue => {}
                    Action::Quit => return Ok(()),
                    Action::End(target) => {
                        let latest = feed.latest();
                        let latest_snapshot = latest.as_ref().or(pending.as_ref());
                        if let Some(snapshot) = latest_snapshot
                            && !snapshot
                                .tasks
                                .iter()
                                .any(|task| task.id == target.id && task.can_end)
                        {
                            app.status = Some(Status::error(format!(
                                "PID {} is no longer available to end.",
                                target.id.pid
                            )));
                            pending = latest.or(pending);
                            continue;
                        }
                        pending = latest.or(pending);
                        app.status = Some(match crate::engine::end(target.id) {
                            Ok(()) => Status::info(format!(
                                "End requested for {} (PID {}).",
                                target.name, target.id.pid
                            )),
                            Err(error) => Status::error(error),
                        });
                    }
                }
            }
            _ => {}
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct EndTarget {
    id: Identity,
    name: String,
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Continue,
    Quit,
    End(EndTarget),
}

enum Mode {
    List,
    Search(String),
    Details(Identity, u16),
    Help(u16),
    Confirm(EndTarget),
}

struct Status {
    message: String,
    color: Color,
}

impl Status {
    fn info(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            color: CYAN,
        }
    }

    fn error(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            color: RED,
        }
    }
}

struct App {
    snapshot: Option<Snapshot>,
    process_read: u64,
    process_write: u64,
    cpu_history: VecDeque<u64>,
    memory_history: VecDeque<u64>,
    query: String,
    sort: Sort,
    descending: bool,
    selected: Option<Identity>,
    table: TableState,
    page_size: usize,
    mode: Mode,
    status: Option<Status>,
    paused: bool,
    demo: bool,
    can_show_confirmation: bool,
}

impl App {
    fn new(demo: bool) -> Self {
        Self {
            snapshot: None,
            process_read: 0,
            process_write: 0,
            cpu_history: VecDeque::with_capacity(HISTORY),
            memory_history: VecDeque::with_capacity(HISTORY),
            query: String::new(),
            sort: Sort::Cpu,
            descending: Sort::Cpu.descending(),
            selected: None,
            table: TableState::default(),
            page_size: 1,
            mode: Mode::List,
            status: None,
            paused: false,
            demo,
            can_show_confirmation: false,
        }
    }

    fn update(&mut self, snapshot: Snapshot) {
        (self.process_read, self.process_write) =
            snapshot
                .tasks
                .iter()
                .fold((0_u64, 0_u64), |(read, write), task| {
                    (
                        read.saturating_add(task.read_per_sec),
                        write.saturating_add(task.write_per_sec),
                    )
                });
        push_sample(&mut self.cpu_history, snapshot.cpu);
        push_sample(&mut self.memory_history, memory_percent(&snapshot));
        self.snapshot = Some(snapshot);
        self.reselect();
    }

    fn visible(&self) -> Vec<&Task> {
        self.snapshot
            .as_ref()
            .map(|snapshot| rows(snapshot, &self.query, self.sort, self.descending))
            .unwrap_or_default()
    }

    fn task(&self, id: Identity) -> Option<&Task> {
        self.snapshot
            .as_ref()?
            .tasks
            .iter()
            .find(|task| task.id == id)
    }

    fn selected_task(&self) -> Option<&Task> {
        self.task(self.selected?)
    }

    fn reselect(&mut self) {
        let rows = self.visible();
        let index = rows
            .iter()
            .position(|task| Some(task.id) == self.selected)
            .unwrap_or_else(|| {
                self.table
                    .selected()
                    .unwrap_or(0)
                    .min(rows.len().saturating_sub(1))
            });
        let selected = rows.get(index).map(|task| task.id);
        self.select(selected, index);
    }

    fn select(&mut self, identity: Option<Identity>, index: usize) {
        self.selected = identity;
        self.table.select(identity.map(|_| index));
    }

    fn navigate(&mut self, code: KeyCode) {
        let rows = self.visible();
        let current = self.table.selected().unwrap_or(0);
        let last = rows.len().saturating_sub(1);
        let index = match code {
            KeyCode::Up => current.saturating_sub(1),
            KeyCode::Down => current.saturating_add(1),
            KeyCode::PageUp => current.saturating_sub(self.page_size),
            KeyCode::PageDown => current.saturating_add(self.page_size),
            KeyCode::Home => 0,
            KeyCode::End => last,
            _ => current,
        }
        .min(last);
        let selected = rows.get(index).map(|task| task.id);
        self.select(selected, index);
    }

    fn set_sort(&mut self, sort: Sort) {
        if self.sort != sort {
            self.sort = sort;
            self.descending = sort.descending();
            self.reselect();
        }
    }

    fn cycle_sort(&mut self, forward: bool) {
        let current = Sort::ALL
            .iter()
            .position(|sort| *sort == self.sort)
            .unwrap_or(0);
        let len = Sort::ALL.len();
        let offset = if forward { 1 } else { len - 1 };
        self.set_sort(Sort::ALL[(current + offset) % len]);
    }

    fn begin_confirmation(&mut self) {
        if self.demo {
            self.status = Some(Status::info("End Task is disabled in demo mode."));
            return;
        }
        if self.paused {
            self.status = Some(Status::info("Press p to resume before ending a process."));
            return;
        }
        if !self.can_show_confirmation {
            self.status = Some(Status::error("Resize the terminal to confirm End Task."));
            return;
        }
        match self.selected_task() {
            Some(task) if task.can_end => {
                self.mode = Mode::Confirm(EndTarget {
                    id: task.id,
                    name: task.name.clone(),
                });
            }
            Some(_) => self.status = Some(Status::error("This process cannot be ended.")),
            None => self.status = Some(Status::info("Select a process to end.")),
        }
    }

    fn key(&mut self, key: KeyEvent) -> Action {
        if key.kind == KeyEventKind::Release {
            return Action::Continue;
        }
        let code = key.code;
        if key.modifiers.contains(KeyModifiers::CONTROL) && code == KeyCode::Char('c') {
            return Action::Quit;
        }
        match &mut self.mode {
            Mode::Confirm(_) => {
                if key.kind != KeyEventKind::Press {
                    return Action::Continue;
                }
                match code {
                    KeyCode::Esc | KeyCode::Char('n' | 'N') => self.mode = Mode::List,
                    KeyCode::Char('y' | 'Y') if self.can_show_confirmation => {
                        let Mode::Confirm(target) = std::mem::replace(&mut self.mode, Mode::List)
                        else {
                            return Action::Continue;
                        };
                        if self.demo
                            || !self.snapshot.as_ref().is_some_and(|snapshot| {
                                snapshot
                                    .tasks
                                    .iter()
                                    .any(|task| task.id == target.id && task.can_end)
                            })
                        {
                            self.status = Some(Status::error(format!(
                                "PID {} is no longer available to end.",
                                target.id.pid
                            )));
                            return Action::Continue;
                        }
                        return Action::End(target);
                    }
                    _ => {}
                }
            }
            Mode::Search(previous) => match code {
                KeyCode::Esc => {
                    self.query.clone_from(previous);
                    self.mode = Mode::List;
                    self.reselect();
                }
                KeyCode::Enter => self.mode = Mode::List,
                KeyCode::Backspace => {
                    self.query.pop();
                    self.reselect();
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.query.clear();
                    self.reselect();
                }
                KeyCode::Char(character)
                    if !wiz_base::terminal::misleading(character)
                        && !key.modifiers.intersects(
                            KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER,
                        )
                        && self.query.len() < 512 =>
                {
                    self.query.push(character);
                    self.reselect();
                }
                _ => {}
            },
            Mode::Help(scroll) | Mode::Details(_, scroll) => match code {
                KeyCode::Up => *scroll = scroll.saturating_sub(1),
                KeyCode::Down => *scroll = scroll.saturating_add(1).min(60),
                KeyCode::Home => *scroll = 0,
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('?' | 'd')
                    if key.kind == KeyEventKind::Press =>
                {
                    self.mode = Mode::List;
                }
                _ => {}
            },
            Mode::List => match code {
                KeyCode::Up
                | KeyCode::Down
                | KeyCode::PageUp
                | KeyCode::PageDown
                | KeyCode::Home
                | KeyCode::End => self.navigate(code),
                _ if key.kind != KeyEventKind::Press => {}
                _ if key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {}
                KeyCode::Char('q') => return Action::Quit,
                KeyCode::Char('/') => self.mode = Mode::Search(self.query.clone()),
                KeyCode::Esc => {
                    self.query.clear();
                    self.status = None;
                    self.reselect();
                }
                KeyCode::Left => self.cycle_sort(false),
                KeyCode::Right => self.cycle_sort(true),
                KeyCode::Char('r') => {
                    self.descending = !self.descending;
                    self.reselect();
                }
                KeyCode::Char(c @ '1'..='6') => {
                    self.set_sort(Sort::ALL[(c as usize) - ('1' as usize)])
                }
                KeyCode::Char('p') => {
                    self.paused = !self.paused;
                    self.status = None;
                }
                KeyCode::Enter | KeyCode::Char('d') => {
                    if let Some(id) = self.selected {
                        self.mode = Mode::Details(id, 0);
                    }
                }
                KeyCode::Char('?') => self.mode = Mode::Help(0),
                KeyCode::Delete => self.begin_confirmation(),
                _ => {}
            },
        }
        Action::Continue
    }
}

fn memory_percent(snapshot: &Snapshot) -> f32 {
    if snapshot.memory_total == 0 {
        return 0.0;
    }
    (100.0 * snapshot.memory_used as f64 / snapshot.memory_total as f64) as f32
}

fn push_sample(history: &mut VecDeque<u64>, percentage: f32) {
    if history.len() == HISTORY {
        history.pop_front();
    }
    history.push_back(percentage.round().clamp(0.0, 100.0) as u64);
}

fn panel(title: impl Into<Line<'static>>) -> Block<'static> {
    Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(Style::new().fg(BORDER))
        .style(Style::new().bg(PANEL).fg(TEXT))
}

fn caption(label: impl Into<String>) -> Line<'static> {
    Line::from(Span::styled(label.into(), Style::new().fg(CYAN).bold()))
}

fn render(frame: &mut Frame<'_>, app: &mut App) {
    let area = frame.area();
    app.can_show_confirmation = area.width >= 24 && area.height >= 5;
    frame.render_widget(Block::default().style(Style::new().bg(BG).fg(TEXT)), area);
    if area.height == 0 || area.width == 0 {
        return;
    }

    let tall = area.height >= 17;
    let wide = area.width >= 102;
    let compact_metrics = area.height >= 7 && !(tall && area.width >= 64);
    let (metrics_height, footer_height) = (
        if tall && area.width >= 64 {
            5
        } else {
            u16::from(compact_metrics)
        },
        if area.height >= 8 {
            2
        } else {
            u16::from(area.height >= 3)
        },
    );
    let header_height = u16::from(area.height >= 4);
    let [header, metrics, search, body, footer] = Layout::vertical([
        Constraint::Length(header_height),
        Constraint::Length(metrics_height),
        Constraint::Length(u16::from(area.height >= 5)),
        Constraint::Fill(1),
        Constraint::Length(footer_height),
    ])
    .areas(area);

    render_header(frame, header, app);
    render_metrics(frame, metrics, app);
    render_search(frame, search, app);
    let show_sidebar = wide && body.height >= 9;
    let (table_area, details_area) = if show_sidebar {
        let [list, details] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Length(34)]).areas(body);
        (list, details)
    } else {
        (body, Rect::default())
    };
    render_table(frame, table_area, app);
    if show_sidebar {
        render_details(
            frame,
            details_area,
            app.selected_task(),
            "Select a process",
            0,
        );
    }
    render_footer(frame, footer, app);
    render_mode(frame, area, app);
}

fn render_header(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let count = app.snapshot.as_ref().map(|snapshot| snapshot.tasks.len());
    let mut spans = vec![Span::styled(" TaskWiz ", Style::new().fg(CYAN).bold())];
    if area.width >= 16 {
        spans.push(Span::styled(
            if app.paused { "PAUSED " } else { "LIVE " },
            Style::new().fg(if app.paused { AMBER } else { CYAN }),
        ));
    }
    if app.demo && area.width >= 21 {
        spans.push(Span::styled(" DEMO ", Style::new().fg(AMBER)));
    }
    if area.width >= 51 {
        spans.push(Span::styled(
            count
                .map(|count| format!("  {count} processes"))
                .unwrap_or_else(|| "  Sampling processes…".into()),
            Style::new().fg(MUTED),
        ));
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::new().bg(PANEL)),
        area,
    );
}

fn render_metrics(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let Some(snapshot) = app.snapshot.as_ref() else {
        return;
    };
    let cpu = format!("{:.1}%", snapshot.cpu);
    let mem = if snapshot.memory_total == 0 {
        "—".into()
    } else {
        format!(
            "{} / {}",
            bytes(snapshot.memory_used),
            bytes(snapshot.memory_total)
        )
    };
    if area.height < 5 {
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(format!(" CPU {cpu}"), Style::new().fg(CYAN)),
                Span::styled(format!("    Memory {mem}"), Style::new().fg(VIOLET)),
            ])),
            area,
        );
        return;
    }

    let [cpu_area, mem_area, io_area] = Layout::horizontal([
        Constraint::Fill(1),
        Constraint::Fill(1),
        Constraint::Length(23),
    ])
    .areas(area);
    render_metric(
        frame,
        cpu_area,
        format!(" CPU {cpu} "),
        CYAN,
        &app.cpu_history,
    );
    render_metric(
        frame,
        mem_area,
        format!(" RAM {mem} "),
        VIOLET,
        &app.memory_history,
    );
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(format!("Read   {}/s", size(app.process_read))),
            Line::from(format!("Write  {}/s", size(app.process_write))),
        ])
        .block(panel(caption(" Process I/O "))),
        io_area,
    );
}

fn render_metric(
    frame: &mut Frame<'_>,
    area: Rect,
    title: String,
    color: Color,
    history: &VecDeque<u64>,
) {
    let columns = usize::from(area.width.saturating_sub(2));
    let samples: Vec<_> = history
        .iter()
        .skip(history.len().saturating_sub(columns))
        .copied()
        .collect();
    frame.render_widget(
        Sparkline::default()
            .block(panel(Line::from(Span::styled(
                title,
                Style::new().fg(color).bold(),
            ))))
            .data(&samples)
            .max(100)
            .style(Style::new().fg(color)),
        area,
    );
}

fn render_search(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let active = matches!(app.mode, Mode::Search(_));
    let budget = usize::from(area.width.saturating_sub(9));
    let chars = app.query.chars().count();
    let query: String = app
        .query
        .chars()
        .skip(chars.saturating_sub(budget))
        .collect();
    let text = if active {
        format!("{query}▏")
    } else if query.is_empty() {
        "Filter by name or PID".into()
    } else {
        query
    };
    let line = Line::from(vec![
        Span::styled(" / ", Style::new().fg(CYAN).bold()),
        Span::styled(
            text,
            Style::new().fg(if active || !app.query.is_empty() {
                TEXT
            } else {
                MUTED
            }),
        ),
    ]);
    frame.render_widget(
        Paragraph::new(line).style(Style::new().bg(if active { SELECTED } else { BG })),
        area,
    );
}

fn column_width(sort: Sort) -> u16 {
    match sort {
        Sort::Name => 0,
        Sort::Cpu => 6,
        Sort::Pid | Sort::Memory | Sort::Read | Sort::Write => 10,
    }
}

fn table_columns(width: u16, sort: Sort) -> Vec<Sort> {
    let mut budget = width.saturating_sub(17);
    let mut columns = vec![Sort::Name];
    for column in std::iter::once(sort).chain(Sort::ALL) {
        let required = column_width(column) + 1;
        if required <= budget && !columns.contains(&column) {
            columns.push(column);
            budget -= required;
        }
    }
    Sort::ALL
        .into_iter()
        .filter(|column| columns.contains(column))
        .collect()
}

fn clean(value: &str) -> String {
    wiz_base::terminal::quoted(value).into_owned()
}

fn task_cell(task: &Task, column: Sort) -> Cell<'static> {
    match column {
        Sort::Name => Cell::from(clean(&task.name)).style(Style::new().fg(TEXT)),
        Sort::Pid => Cell::from(task.id.pid.to_string()).style(Style::new().fg(MUTED)),
        Sort::Cpu => Cell::from(format!("{:.1}%", task.cpu)).style(Style::new().fg(CYAN)),
        Sort::Memory => Cell::from(bytes(task.memory)).style(Style::new().fg(VIOLET)),
        Sort::Read => Cell::from(size(task.read_per_sec)),
        Sort::Write => Cell::from(size(task.write_per_sec)),
    }
}

fn render_table(frame: &mut Frame<'_>, area: Rect, app: &mut App) {
    let use_border = area.height >= 4 && area.width >= 12;
    let use_header = area.height >= 2 && area.width >= 12;
    app.page_size = usize::from(
        area.height
            .saturating_sub(if use_border { 2 } else { 0 })
            .saturating_sub(u16::from(use_header))
            .max(1),
    );
    let visible = app.visible();
    if visible.is_empty() {
        let message = if app.snapshot.is_none() {
            "Sampling processes…"
        } else if app.query.trim().is_empty() {
            "No processes available"
        } else {
            "No matches"
        };
        let mut empty = Paragraph::new(message).style(Style::new().fg(MUTED));
        if use_border {
            empty = empty.block(panel(caption(" Processes ")));
        }
        frame.render_widget(empty, area);
        return;
    }
    let columns = table_columns(area.width, app.sort);
    let processes: Vec<_> = visible
        .iter()
        .map(|task| Row::new(columns.iter().map(|sort| task_cell(task, *sort))))
        .collect();
    let widths = columns.iter().map(|sort| {
        if *sort == Sort::Name {
            Constraint::Fill(1)
        } else {
            Constraint::Length(column_width(*sort))
        }
    });
    let total = app
        .snapshot
        .as_ref()
        .map_or(0, |snapshot| snapshot.tasks.len());
    let table_title = if visible.len() != total {
        format!(" Processes · {} of {total} ", visible.len())
    } else {
        format!(" Processes · {total} ")
    };
    let mut table = Table::new(processes, widths)
        .style(Style::new().fg(TEXT).bg(PANEL))
        .row_highlight_style(Style::new().bg(SELECTED).add_modifier(Modifier::BOLD))
        .highlight_symbol("▌ ")
        .highlight_spacing(HighlightSpacing::Always)
        .column_spacing(1);
    if use_header {
        table = table.header(Row::new(columns.into_iter().map(|column| {
            let style = Style::new().bold();
            if column == app.sort {
                let marker = if app.descending { "↓" } else { "↑" };
                Cell::from(format!("{}{marker}", column.label())).style(style.fg(CYAN))
            } else {
                Cell::from(column.label()).style(style.fg(MUTED))
            }
        })));
    }
    if use_border {
        table = table.block(panel(caption(table_title)));
    }
    frame.render_stateful_widget(table, area, &mut app.table);
}

fn render_details(
    frame: &mut Frame<'_>,
    area: Rect,
    task: Option<&Task>,
    missing: &str,
    scroll: u16,
) {
    let Some(task) = task else {
        frame.render_widget(
            Paragraph::new(missing).block(panel(caption(" Details "))),
            area,
        );
        return;
    };
    let lines = vec![
        Line::from(Span::styled(
            clean(&task.name),
            Style::new().fg(TEXT).bold(),
        )),
        detail_line("PID", task.id.pid.to_string()),
        detail_line(
            "Parent PID",
            task.parent
                .map_or_else(|| "—".into(), |pid| pid.to_string()),
        ),
        detail_line("State", clean(&task.status)),
        detail_line("CPU", format!("{:.1}%", task.cpu)),
        detail_line("Memory", bytes(task.memory)),
        detail_line("Read", format!("{}/s", size(task.read_per_sec))),
        detail_line("Write", format!("{}/s", size(task.write_per_sec))),
        Line::from(Span::styled("Executable", Style::new().fg(MUTED))),
        Line::from(if task.path.is_empty() {
            "Unavailable".into()
        } else {
            clean(&task.path)
        }),
    ];
    frame.render_widget(
        Paragraph::new(lines)
            .block(panel(caption(" Details ")))
            .scroll((scroll, 0))
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn detail_line(label: &str, value: String) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label}  "), Style::new().fg(MUTED)),
        Span::raw(value),
    ])
}

fn render_footer(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let keys = if matches!(app.mode, Mode::Search(_)) {
        " Enter Apply   Esc Cancel   Ctrl+U Clear"
    } else if area.width >= 86 {
        " ↑↓ Move   ←→ Sort   / Filter   p Pause   Enter Details   Del End   ? Help   q Quit"
    } else if area.width >= 48 {
        " / Filter   ←→ Sort   p Pause   ? Help   q Quit"
    } else {
        " / Filter   ? Help   q Quit"
    };
    let mut lines = vec![Line::styled(keys, Style::new().fg(MUTED))];
    if let Some(status) = &app.status {
        let feedback = Line::styled(
            format!(" {}", clean(&status.message)),
            Style::new().fg(status.color),
        );
        if area.height == 1 {
            lines[0] = feedback;
        } else {
            lines.insert(0, feedback);
        }
    } else if area.height >= 2 {
        let sort = format!(
            " {} {}",
            app.sort.label(),
            if app.descending { "↓" } else { "↑" },
        );
        let progress = app
            .table
            .selected()
            .map_or_else(String::new, |index| format!("  ·  Row {}", index + 1));
        lines.insert(
            0,
            Line::styled(format!("{sort}{progress}"), Style::new().fg(CYAN)),
        );
    }
    frame.render_widget(Paragraph::new(lines).style(Style::new().bg(BG)), area);
}

fn popup(area: Rect, max_width: u16, max_height: u16) -> Rect {
    let width = max_width.min(area.width);
    let height = max_height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

fn render_mode(frame: &mut Frame<'_>, area: Rect, app: &App) {
    match &app.mode {
        Mode::Details(id, scroll) => {
            let modal = popup(area, 68, 16);
            frame.render_widget(Clear, modal);
            render_details(
                frame,
                modal,
                app.task(*id),
                "This process has exited.",
                *scroll,
            );
        }
        Mode::Help(scroll) => {
            let modal = popup(area, 56, 14);
            frame.render_widget(Clear, modal);
            frame.render_widget(
                Paragraph::new(vec![
                    detail_line("↑ / ↓", "Move through processes".into()),
                    detail_line("PgUp / PgDn", "Move one page".into()),
                    detail_line("Home / End", "First or last process".into()),
                    detail_line("← / →", "Choose sort column (or 1–6)".into()),
                    detail_line("r", "Reverse sort order".into()),
                    detail_line("/", "Filter by name or PID".into()),
                    detail_line("p", "Pause or resume the live list".into()),
                    detail_line("Enter", "Show process details".into()),
                    detail_line("Delete", "Review End Task while live".into()),
                    detail_line("q / Ctrl+C", "Quit".into()),
                    detail_line("Esc", "Close this window".into()),
                ])
                .block(panel(caption(" Keyboard shortcuts ")))
                .scroll((*scroll, 0))
                .wrap(Wrap { trim: false }),
                modal,
            );
        }
        Mode::Confirm(target) => {
            let modal = popup(area, 64, 7);
            frame.render_widget(Clear, modal);
            let title = Line::styled(" End Task ", Style::new().fg(RED).bold());
            let block = panel(title).border_style(Style::new().fg(RED));
            let interior = block.inner(modal);
            frame.render_widget(block, modal);
            let [pid, name, keys] = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(1),
                    Constraint::Fill(1),
                    Constraint::Length(1),
                ])
                .areas(interior);
            frame.render_widget(
                Paragraph::new(format!("PID {}", target.id.pid)).style(Style::new().fg(RED).bold()),
                pid,
            );
            frame.render_widget(
                Paragraph::new(clean(&target.name)).wrap(Wrap { trim: false }),
                name,
            );
            let instructions = if app.can_show_confirmation {
                "Y End   N/Esc Cancel"
            } else {
                "Esc Cancel"
            };
            frame.render_widget(
                Paragraph::new(instructions).style(Style::new().fg(AMBER)),
                keys,
            );
        }
        Mode::List | Mode::Search(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    fn task(pid: u32, started: u64, name: &str, cpu: f32) -> Task {
        Task {
            id: Identity { pid, started },
            name: name.into(),
            cpu,
            can_end: true,
            ..Task::default()
        }
    }

    fn snapshot(tasks: Vec<Task>) -> Snapshot {
        Snapshot {
            cpu: 38.0,
            memory_used: 4 * (1 << 30),
            memory_total: 16 * (1 << 30),
            tasks,
            #[cfg(feature = "desktop")]
            machine: Default::default(),
        }
    }

    fn press(app: &mut App, code: KeyCode) -> Action {
        app.key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn draw(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .chunks(usize::from(width))
            .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn navigation_scrolls_and_keeps_identity_after_reordering() {
        let mut app = App::new(false);
        app.update(snapshot(
            (1..=16)
                .map(|pid| task(pid, 1, &format!("proc-{pid}"), pid as f32))
                .collect(),
        ));
        press(&mut app, KeyCode::End);
        let selected = app.selected.unwrap();
        let screen = draw(&mut app, 76, 11);
        assert!(screen.contains("proc-1 "));
        assert!(app.table.offset() > 0);

        press(&mut app, KeyCode::Char('r'));
        app.update(snapshot(vec![
            task(1, 1, "proc-1", 99.0),
            task(2, 1, "proc-2", 0.0),
        ]));
        assert_eq!(app.selected, Some(selected));
        assert_eq!(app.table.selected(), Some(1));
    }

    #[test]
    fn filtering_applies_live_and_cancels_to_previous_query() {
        let mut app = App::new(false);
        app.update(snapshot(vec![
            task(12, 1, "editor", 2.0),
            task(42, 1, "shell", 4.0),
        ]));
        press(&mut app, KeyCode::Char('/'));
        press(&mut app, KeyCode::Char('1'));
        assert_eq!(app.selected.unwrap().pid, 12);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.query, "1");
        press(&mut app, KeyCode::Char('/'));
        press(&mut app, KeyCode::Char('x'));
        assert!(draw(&mut app, 28, 8).contains("No matches"));
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.query, "1");
        assert_eq!(app.selected.unwrap().pid, 12);
    }

    #[test]
    fn paused_view_cannot_end_a_task_and_names_keep_visible_boundaries() {
        let mut app = App::new(false);
        app.update(snapshot(vec![task(42, 1, "ab\u{202e}cd", 1.0)]));
        let screen = draw(&mut app, 100, 24);
        assert!(screen.contains(r"ab\u{202e}cd"));
        assert!(!screen.contains('\u{202e}'));
        press(&mut app, KeyCode::Char('/'));
        press(&mut app, KeyCode::Char('\u{2067}'));
        assert!(app.query.is_empty());
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Char('p'));
        press(&mut app, KeyCode::Delete);
        assert!(draw(&mut app, 100, 24).contains("Press p to resume"));
        assert_eq!(press(&mut app, KeyCode::Char('y')), Action::Continue);
        press(&mut app, KeyCode::Char('p'));
        press(&mut app, KeyCode::Delete);
        let screen = draw(&mut app, 100, 24);
        assert!(screen.contains("PID 42"));
        assert!(screen.contains(r"ab\u{202e}cd"));
        assert_eq!(press(&mut app, KeyCode::Esc), Action::Continue);
    }

    #[test]
    fn end_requires_confirmation_for_the_original_identity() {
        let mut app = App::new(false);
        app.update(snapshot(vec![
            task(1, 5, "editor", 2.0),
            task(2, 3, "shell", 1.0),
        ]));
        draw(&mut app, 80, 24);
        assert_eq!(press(&mut app, KeyCode::Delete), Action::Continue);
        let screen = draw(&mut app, 28, 8);
        assert!(screen.contains("PID 1"));
        assert!(screen.contains("editor"));
        assert!(screen.contains("Y End"));
        assert_eq!(press(&mut app, KeyCode::Enter), Action::Continue);

        app.update(snapshot(vec![
            task(1, 5, "editor", 2.0),
            task(2, 3, "shell", 3.0),
        ]));
        assert_eq!(
            press(&mut app, KeyCode::Char('y')),
            Action::End(EndTarget {
                id: Identity { pid: 1, started: 5 },
                name: "editor".into()
            }),
        );
        press(&mut app, KeyCode::Delete);
        app.update(snapshot(vec![task(1, 6, "reused", 4.0)]));
        assert_eq!(press(&mut app, KeyCode::Char('y')), Action::Continue);
    }

    #[test]
    fn details_stay_on_the_process_that_was_opened() {
        let mut app = App::new(false);
        app.update(snapshot(vec![
            task(1, 5, "editor", 2.0),
            task(2, 3, "shell", 1.0),
        ]));
        press(&mut app, KeyCode::Enter);
        assert!(draw(&mut app, 80, 24).contains("editor"));
        app.update(snapshot(vec![task(2, 3, "shell", 1.0)]));
        let screen = draw(&mut app, 80, 24);
        assert!(screen.contains("This process has exited."));
    }

    #[test]
    fn demo_blocks_end_and_compact_render_remains_available() {
        let mut app = App::new(true);
        app.update(snapshot(vec![task(42, 1, "editor", 2.0)]));
        draw(&mut app, 80, 24);
        assert_eq!(press(&mut app, KeyCode::Delete), Action::Continue);
        assert_eq!(press(&mut app, KeyCode::Char('y')), Action::Continue);
        let wide = draw(&mut app, 108, 24);
        assert!(wide.contains("End Task is disabled"));
        assert!(wide.contains("Process I/O"));
        assert!(wide.contains("Executable"));
        assert!(draw(&mut app, 20, 5).contains("editor"));
        assert!(!draw(&mut app, 1, 1).is_empty());
    }
}
