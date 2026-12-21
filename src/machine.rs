use sysinfo::{Networks, System};

#[derive(Clone, Debug, Default)]
pub struct Machine {
    pub cores: Vec<f32>,
    pub processor: String,
    pub swap: (u64, u64),
    pub uptime: Option<u64>,
    pub adapters: Vec<Adapter>,
}

#[derive(Clone, Debug)]
pub struct Adapter {
    pub name: String,
    pub state: String,
    pub rates: [u64; 2],
    pub totals: [u64; 2],
    pub errors: [u64; 2],
    pub addresses: String,
}

impl Machine {
    pub fn sample(system: &System, networks: Option<&mut Networks>, elapsed: Option<f64>) -> Self {
        let mut adapters = Vec::new();
        if let Some(networks) = networks {
            networks.refresh(true);
            for (name, data) in networks.iter() {
                let rates = [data.received(), data.transmitted()].map(|bytes| {
                    elapsed
                        .filter(|s| *s > 0.0)
                        .map_or(0, |s| (bytes as f64 / s) as u64)
                });
                adapters.push(Adapter {
                    name: name.to_string_lossy().into_owned(),
                    state: data.operational_state().to_string(),
                    rates,
                    totals: [data.total_received(), data.total_transmitted()],
                    errors: [
                        data.total_errors_on_received(),
                        data.total_errors_on_transmitted(),
                    ],
                    addresses: data
                        .ip_networks()
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("   "),
                });
            }
            adapters.sort_by(|a, b| a.name.cmp(&b.name));
        }
        Self {
            cores: system.cpus().iter().map(|cpu| cpu.usage()).collect(),
            processor: system
                .cpus()
                .first()
                .map_or_else(String::new, |cpu| cpu.brand().to_owned()),
            swap: (system.used_swap(), system.total_swap()),
            uptime: System::uptime().ok(),
            adapters,
        }
    }

    pub fn demo(tick: u64) -> Self {
        let wave = |n: u64| ((tick as f32 * 0.28 + n as f32 * 1.8).sin() + 1.0) * 28.0 + 9.0;
        Self {
            cores: (0..12).map(wave).collect(),
            processor: "Demo processor".into(),
            swap: (768 << 20, 4 << 30),
            uptime: Some(184625 + tick),
            adapters: ["Wi-Fi", "Ethernet"]
                .into_iter()
                .enumerate()
                .map(|(i, name)| Adapter {
                    name: name.into(),
                    state: "Up".into(),
                    rates: [
                        (wave(i as u64) * 60000.0) as u64,
                        (wave(i as u64 + 3) * 5200.0) as u64,
                    ],
                    totals: [12 << 30, 2 << 30],
                    errors: [0, 0],
                    addresses: format!("192.0.2.{}/24", 10 + i),
                })
                .collect(),
        }
    }
}
