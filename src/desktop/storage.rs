use super::probe::output;
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;

pub struct Volume {
    pub mount: String,
    pub detail: String,
    pub total: u64,
    pub free: u64,
    pub io: Option<[u64; 2]>,
}
impl Volume {
    pub fn used_percent(&self) -> Option<f32> {
        (self.total > 0).then(|| {
            100.0 * (self.total.saturating_sub(self.free) as f64 / self.total as f64) as f32
        })
    }
}

pub fn volumes() -> Result<Vec<Volume>, String> {
    let disks =
        sysinfo::Disks::new_with_refreshed_list().map_err(|_| "Cannot read mounted volumes.")?;
    let mut list: Vec<_> = disks
        .iter()
        .map(|disk| {
            let detail = [
                disk.name().to_string_lossy().into_owned(),
                disk.file_system().to_string_lossy().into_owned(),
                disk.kind().to_string(),
                if disk.is_removable() { "Removable" } else { "" }.into(),
                if disk.is_read_only() { "Read-only" } else { "" }.into(),
            ]
            .into_iter()
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join("   ·   ");
            let io = disk.usage();
            let counters = [io.total_read_bytes, io.total_written_bytes];
            Volume {
                io: (counters != [0, 0]).then_some(counters),
                mount: disk.mount_point().display().to_string(),
                detail,
                total: disk.total_space(),
                free: disk.available_space(),
            }
        })
        .collect();
    list.sort_by(|a, b| a.mount.cmp(&b.mount));
    if list.is_empty() {
        return Err("No mounted volumes reported.".into());
    }
    Ok(list)
}

pub fn demo_volumes() -> Vec<Volume> {
    [
        ("C:\\", "System   ·   NTFS   ·   SSD", 476, 168),
        ("D:\\", "Projects   ·   NTFS   ·   SSD", 953, 76),
        ("E:\\", "Backup   ·   exFAT   ·   Removable", 1863, 1340),
    ]
    .into_iter()
    .map(|(mount, detail, total, free)| Volume {
        mount: mount.into(),
        detail: detail.into(),
        total: total << 30,
        io: Some([total << 26, total << 24]),
        free: free << 30,
    })
    .collect()
}

pub struct Drive {
    pub name: String,
    pub passed: Option<bool>,
    pub detail: String,
}

pub fn demo_drives() -> Vec<Drive> {
    vec![
        Drive {
            name: "NVMe 512 GB".into(),
            passed: Some(true),
            detail: "38 °C   ·   2,604 hours   ·   4% endurance used   ·   0 media errors".into(),
        },
        Drive {
            name: "NVMe 1 TB".into(),
            passed: Some(true),
            detail: "42 °C   ·   1,807 hours   ·   2% endurance used   ·   0 media errors".into(),
        },
        Drive {
            name: "USB disk 2 TB".into(),
            passed: None,
            detail: "The USB bridge does not report SMART data.".into(),
        },
    ]
}

fn report(device: &str, data: &Value) -> Drive {
    let name = data["model_name"]
        .as_str()
        .map_or_else(|| device.to_string(), |m| format!("{m}   ·   {device}"));
    let health = &data["nvme_smart_health_information_log"];
    let mut detail = Vec::new();
    for (value, unit) in [
        (&data["temperature"]["current"], " °C"),
        (&data["power_on_time"]["hours"], " hours"),
        (&health["percentage_used"], "% endurance used"),
        (&health["media_errors"], " media errors"),
        (&health["critical_warning"], " critical warning mask"),
    ] {
        if let Some(n) = value.as_i64() {
            detail.push(format!("{n}{unit}"));
        }
    }
    if let Some(attributes) = data["ata_smart_attributes"]["table"].as_array() {
        for a in attributes {
            let label = match a["id"].as_u64() {
                Some(5) => "reallocated sectors",
                Some(197) => "pending sectors",
                Some(198) => "uncorrectable sectors",
                _ => continue,
            };
            if let Some(n) = a["raw"]["value"].as_u64() {
                detail.push(format!("{n} {label}"));
            }
        }
    }
    let passed = data["smart_status"]["passed"].as_bool();
    if passed.is_none() {
        detail.push(
            data["smartctl"]["messages"]
                .as_array()
                .and_then(|a| a.last())
                .and_then(|v| v["string"].as_str())
                .unwrap_or("No SMART status. Check device support and read permissions.")
                .to_owned(),
        );
    }
    Drive {
        name,
        passed,
        detail: detail.join("   ·   "),
    }
}

fn smartctl() -> Result<PathBuf, String> {
    #[cfg(windows)]
    let paths = ["ProgramFiles", "ProgramFiles(x86)"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|p| PathBuf::from(p).join(r"smartmontools\bin\smartctl.exe"));
    #[cfg(not(windows))]
    let paths = [
        "/usr/sbin/smartctl",
        "/usr/bin/smartctl",
        "/usr/local/sbin/smartctl",
        "/usr/local/bin/smartctl",
        "/opt/homebrew/sbin/smartctl",
        "/opt/homebrew/bin/smartctl",
    ]
    .into_iter()
    .map(PathBuf::from);
    paths
        .into_iter()
        .find(|p| p.is_absolute() && p.is_file())
        .ok_or_else(|| {
            "SMART unavailable. Install smartmontools in its standard location and try again."
                .into()
        })
}

pub fn smart() -> Result<Vec<Drive>, String> {
    let exe = smartctl()?;
    let mut scan = Command::new(&exe);
    scan.args(["--scan", "-j"]);
    let json: Value = serde_json::from_slice(&output(scan, true)?).map_err(
        |_| "Could not read the smartctl device list. Check smartmontools JSON support.",
    )?;
    let mut drives = Vec::new();
    for device in json["devices"].as_array().into_iter().flatten() {
        let Some(name) = device["name"].as_str().filter(|n| !n.starts_with('-')) else {
            continue;
        };
        let mut cmd = Command::new(&exe);
        cmd.args(["-j", "-a", "-n", "standby"]);
        if let Some(kind) = device["type"].as_str() {
            cmd.args(["-d", kind]);
        }
        cmd.arg(name);
        // Failing drives can return valid JSON and a nonzero exit status.
        drives.push(
            match output(cmd, true).and_then(|b| {
                serde_json::from_slice(&b).map_err(|_| "No SMART data returned.".to_string())
            }) {
                Ok(data) => report(name, &data),
                Err(detail) => Drive {
                    name: name.into(),
                    passed: None,
                    detail,
                },
            },
        );
    }
    if drives.is_empty() {
        return Err("No SMART devices found. Check device support and read permissions.".into());
    }
    Ok(drives)
}

#[test]
fn distinguishes_failed_and_unreadable_devices() {
    use serde_json::json;
    let failed = report(
        "test",
        &json!({"smart_status":{"passed":false},"temperature":{"current":48},"ata_smart_attributes":{"table":[{"id":197,"raw":{"value":3}}]}}),
    );
    assert_eq!(failed.passed, Some(false));
    assert!(failed.detail.contains("3 pending") && failed.detail.contains("48 °C"));
    assert_eq!(report("test", &json!({})).passed, None);
    let ok = report(
        "test",
        &json!({"smart_status":{"passed":true},"nvme_smart_health_information_log":{"percentage_used":22}}),
    );
    assert_eq!(ok.passed, Some(true));
    assert!(ok.detail.contains("22% endurance"));
    let mut disk = demo_volumes().remove(0);
    disk.total = 0;
    assert_eq!(disk.used_percent(), None);
}
