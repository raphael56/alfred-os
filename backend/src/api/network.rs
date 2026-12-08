use axum::Json;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tokio::process::Command;

#[derive(Serialize, Deserialize)]
pub struct MemInfo {
    pub total_gb: f64,
    pub used_gb: f64,
    pub used_pct: f64,
}

#[derive(Serialize, Deserialize)]
pub struct DiskInfo {
    pub mount: String,
    pub total_gb: f64,
    pub used_gb: f64,
    pub used_pct: f64,
}

#[derive(Serialize, Deserialize)]
pub struct MachineStatus {
    pub name: String,
    pub role: String,
    pub ip_lan: String,
    pub ip_tailscale: Option<String>,
    pub os: String,
    pub online: bool,
    pub uptime_secs: Option<f64>,
    pub cpu_load1: Option<f64>,
    pub cpu_temp_c: Option<f64>,
    pub memory: Option<MemInfo>,
    pub disks: Vec<DiskInfo>,
}

#[derive(Serialize, Deserialize)]
pub struct ContainerStatus {
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub cpu_pct: String,
    pub mem_usage: String,
    pub mem_pct: String,
}

#[derive(Serialize, Deserialize)]
pub struct ServiceStatus {
    pub name: String,
    pub active: bool,
    pub description: String,
}

#[derive(Serialize, Deserialize)]
pub struct NetworkStatusResponse {
    pub machines: Vec<MachineStatus>,
    pub docker: Vec<ContainerStatus>,
    pub services: Vec<ServiceStatus>,
    pub checked_at: String,
}

#[utoipa::path(get, path = "/network/status", responses((status = 200, description = "Network status")))]
pub async fn get_network_status() -> Json<NetworkStatusResponse> {
    let (imac, pi, macbook, windows, docker, services) = tokio::join!(
        get_local_metrics(),
        get_remote_linux_metrics(
            "192.168.1.123",
            "Raspberry Pi",
            "Domotique",
            "192.168.1.123",
            Some("100.90.90.115".to_string()),
        ),
        get_remote_linux_metrics(
            "192.168.1.167",
            "MacBook Pro",
            "Démo LIZHY",
            "192.168.1.167",
            Some("100.86.248.120".to_string()),
        ),
        get_remote_windows_metrics(
            "192.168.1.225",
            "Windows PC",
            "PC personnel",
            "192.168.1.225",
            Some("100.81.115.84".to_string()),
        ),
        get_docker_stats(),
        get_systemd_services(),
    );

    Json(NetworkStatusResponse {
        machines: vec![imac, pi, macbook, windows],
        docker,
        services,
        checked_at: Utc::now().to_rfc3339(),
    })
}

async fn get_local_metrics() -> MachineStatus {
    let mut s = MachineStatus {
        name: "iMac".to_string(),
        role: "Hub serveur".to_string(),
        ip_lan: "192.168.1.220".to_string(),
        ip_tailscale: Some("100.87.7.8".to_string()),
        os: "Debian Linux".to_string(),
        online: true,
        uptime_secs: None,
        cpu_load1: None,
        cpu_temp_c: None,
        memory: None,
        disks: vec![],
    };

    // Load average 1m
    if let Ok(raw) = tokio::fs::read_to_string("/proc/loadavg").await {
        s.cpu_load1 = raw.split_whitespace().next().and_then(|v| v.parse().ok());
    }

    // Uptime
    if let Ok(raw) = tokio::fs::read_to_string("/proc/uptime").await {
        s.uptime_secs = raw.split_whitespace().next().and_then(|v| v.parse().ok());
    }

    // CPU temperature — scan thermal zones, take first sane value
    for i in 0..8u8 {
        let path = format!("/sys/class/thermal/thermal_zone{}/temp", i);
        if let Ok(raw) = tokio::fs::read_to_string(&path).await {
            if let Ok(millic) = raw.trim().parse::<i64>() {
                let c = millic as f64 / 1000.0;
                if (20.0..=105.0).contains(&c) {
                    s.cpu_temp_c = Some(round1(c));
                    break;
                }
            }
        }
    }

    // Memory
    if let Ok(raw) = tokio::fs::read_to_string("/proc/meminfo").await {
        let mem = parse_meminfo(&raw);
        if let (Some(&total), Some(&avail)) = (mem.get("MemTotal"), mem.get("MemAvailable")) {
            if total > 0 {
                let used = total - avail;
                s.memory = Some(MemInfo {
                    total_gb: round2(total as f64 / 1_048_576.0),
                    used_gb: round2(used as f64 / 1_048_576.0),
                    used_pct: round1(used as f64 / total as f64 * 100.0),
                });
            }
        }
    }

    // Disks
    for mount in ["/", "/mnt/data"] {
        if let Some(d) = disk_via_df(mount).await {
            s.disks.push(d);
        }
    }

    s
}

async fn get_remote_linux_metrics(
    host: &str,
    name: &str,
    role: &str,
    ip_lan: &str,
    ip_tailscale: Option<String>,
) -> MachineStatus {
    let mut s = MachineStatus {
        name: name.to_string(),
        role: role.to_string(),
        ip_lan: ip_lan.to_string(),
        ip_tailscale,
        os: "Linux".to_string(),
        online: false,
        uptime_secs: None,
        cpu_load1: None,
        cpu_temp_c: None,
        memory: None,
        disks: vec![],
    };

    // One-liner bash → KEY=VALUE lines
    let script = concat!(
        "printf 'LOAD=%s\\n' $(awk '{print $1}' /proc/loadavg);",
        "printf 'UPTIME=%s\\n' $(awk '{print $1}' /proc/uptime);",
        "printf 'MEM_TOTAL=%s\\n' $(awk '/MemTotal/{print $2}' /proc/meminfo);",
        "printf 'MEM_AVAIL=%s\\n' $(awk '/MemAvailable/{print $2}' /proc/meminfo);",
        "printf 'TEMP=%s\\n' $(cat /sys/class/thermal/thermal_zone0/temp 2>/dev/null || echo 0);",
        "df -k / | awk 'NR==2{printf \"DISK_TOT=%s\\nDISK_USED=%s\\n\",$2,$3}'",
    );

    let out = Command::new("ssh")
        .args([
            "-F", "/dev/null",
            "-o", "ConnectTimeout=5",
            "-o", "BatchMode=yes",
            "-o", "StrictHostKeyChecking=no",
            "-o", "UserKnownHostsFile=/dev/null",
            "-i", "/root/.ssh/server-ia-raspberrypi",
            "-l", "raphael56",
            host,
            script,
        ])
        .output()
        .await;

    if let Ok(o) = out {
        if o.status.success() {
            s.online = true;
            let text = String::from_utf8_lossy(&o.stdout);
            let kv = parse_kv(&text);

            s.cpu_load1 = kv.get("LOAD").and_then(|v| v.parse().ok());
            s.uptime_secs = kv.get("UPTIME").and_then(|v| v.parse().ok());

            if let Some(raw_temp) = kv.get("TEMP").and_then(|v| v.parse::<i64>().ok()) {
                let c = raw_temp as f64 / 1000.0;
                if (20.0..=105.0).contains(&c) {
                    s.cpu_temp_c = Some(round1(c));
                }
            }

            if let (Some(tot), Some(avail)) = (
                kv.get("MEM_TOTAL").and_then(|v| v.parse::<u64>().ok()),
                kv.get("MEM_AVAIL").and_then(|v| v.parse::<u64>().ok()),
            ) {
                if tot > 0 {
                    let used = tot - avail;
                    s.memory = Some(MemInfo {
                        total_gb: round2(tot as f64 / 1_048_576.0),
                        used_gb: round2(used as f64 / 1_048_576.0),
                        used_pct: round1(used as f64 / tot as f64 * 100.0),
                    });
                }
            }

            if let (Some(tot_kb), Some(used_kb)) = (
                kv.get("DISK_TOT").and_then(|v| v.parse::<u64>().ok()),
                kv.get("DISK_USED").and_then(|v| v.parse::<u64>().ok()),
            ) {
                if tot_kb > 0 {
                    s.disks.push(DiskInfo {
                        mount: "/".to_string(),
                        total_gb: round1(tot_kb as f64 / 1_048_576.0),
                        used_gb: round1(used_kb as f64 / 1_048_576.0),
                        used_pct: round1(used_kb as f64 / tot_kb as f64 * 100.0),
                    });
                }
            }
        }
    }

    s
}

async fn get_remote_macos_metrics(
    host: &str,
    name: &str,
    role: &str,
    ip_lan: &str,
    ip_tailscale: Option<String>,
) -> MachineStatus {
    let mut s = MachineStatus {
        name: name.to_string(),
        role: role.to_string(),
        ip_lan: ip_lan.to_string(),
        ip_tailscale,
        os: "macOS".to_string(),
        online: false,
        uptime_secs: None,
        cpu_load1: None,
        cpu_temp_c: None,
        memory: None,
        disks: vec![],
    };

    // macOS one-liner — use full paths (SSH has restricted PATH on macOS)
    let script = concat!(
        "printf 'LOAD=%s\\n' $(/usr/sbin/sysctl -n vm.loadavg | awk '{print $2}');",
        "printf 'MEM_TOTAL=%s\\n' $(/usr/sbin/sysctl -n hw.memsize);",
        // vm_stat gives pages (4096 bytes each) — compute used = active+wired+compressed
        "/usr/bin/vm_stat | awk '/Pages active/{a=$3} /Pages wired/{w=$4} /Pages occupied by compressor/{c=$5} END{printf \"MEM_USED_PAGES=%d\\n\",a+w+c}';",
        "printf 'BOOT=%s\\n' $(/usr/sbin/sysctl -n kern.boottime | awk '{print $4}' | tr -d ',');",
        "df -k / | awk 'NR==2{printf \"DISK_TOT=%s\\nDISK_USED=%s\\n\",$2,$3}'",
    );

    let out = Command::new("ssh")
        .args([
            "-F", "/dev/null",
            "-o", "ConnectTimeout=5",
            "-o", "BatchMode=yes",
            "-o", "StrictHostKeyChecking=no",
            "-o", "UserKnownHostsFile=/dev/null",
            "-i", "/root/.ssh/server-ia-raspberrypi",
            host,
            script,
        ])
        .output()
        .await;

    if let Ok(o) = out {
        if o.status.success() {
            s.online = true;
            let text = String::from_utf8_lossy(&o.stdout);
            let kv = parse_kv(&text);

            s.cpu_load1 = kv.get("LOAD").and_then(|v| v.parse().ok());

            // Uptime from boot timestamp
            if let Some(boot_ts) = kv.get("BOOT").and_then(|v| v.parse::<i64>().ok()) {
                let now = Utc::now().timestamp();
                if now > boot_ts {
                    s.uptime_secs = Some((now - boot_ts) as f64);
                }
            }

            // Memory: total bytes + used pages * 4096
            if let (Some(total_bytes), Some(used_pages)) = (
                kv.get("MEM_TOTAL").and_then(|v| v.parse::<u64>().ok()),
                kv.get("MEM_USED_PAGES").and_then(|v| v.parse::<u64>().ok()),
            ) {
                if total_bytes > 0 {
                    let used_bytes = used_pages * 4096;
                    s.memory = Some(MemInfo {
                        total_gb: round2(total_bytes as f64 / 1_073_741_824.0),
                        used_gb: round2(used_bytes as f64 / 1_073_741_824.0),
                        used_pct: round1(used_bytes as f64 / total_bytes as f64 * 100.0),
                    });
                }
            }

            if let (Some(tot_kb), Some(used_kb)) = (
                kv.get("DISK_TOT").and_then(|v| v.parse::<u64>().ok()),
                kv.get("DISK_USED").and_then(|v| v.parse::<u64>().ok()),
            ) {
                if tot_kb > 0 {
                    s.disks.push(DiskInfo {
                        mount: "/".to_string(),
                        total_gb: round1(tot_kb as f64 / 1_048_576.0),
                        used_gb: round1(used_kb as f64 / 1_048_576.0),
                        used_pct: round1(used_kb as f64 / tot_kb as f64 * 100.0),
                    });
                }
            }
        }
    }

    s
}

async fn get_remote_windows_metrics(
    host: &str,
    name: &str,
    role: &str,
    ip_lan: &str,
    ip_tailscale: Option<String>,
) -> MachineStatus {
    let mut s = MachineStatus {
        name: name.to_string(),
        role: role.to_string(),
        ip_lan: ip_lan.to_string(),
        ip_tailscale,
        os: "Windows".to_string(),
        online: false,
        uptime_secs: None,
        cpu_load1: None,
        cpu_temp_c: None,
        memory: None,
        disks: vec![],
    };

    // PowerShell one-liner via cmd.exe → KEY=VALUE lines
    let ps_script = concat!(
        "$os=Get-WmiObject Win32_OperatingSystem;",
        "$cpu=(Get-WmiObject Win32_Processor|Measure-Object -Property LoadPercentage -Average).Average;",
        "$disk=Get-WmiObject Win32_LogicalDisk -Filter 'DeviceID=''C:''';",
        "$uptime=((Get-Date)-$os.ConvertToDateTime($os.LastBootUpTime)).TotalSeconds;",
        "Write-Output ('LOAD='+$cpu);",
        "Write-Output ('MEM_TOTAL='+$os.TotalVisibleMemorySize);",
        "Write-Output ('MEM_AVAIL='+$os.FreePhysicalMemory);",
        "Write-Output ('UPTIME='+[int]$uptime);",
        "Write-Output ('DISK_TOT='+[int]($disk.Size/1024));",
        "Write-Output ('DISK_USED='+[int](($disk.Size-$disk.FreeSpace)/1024))",
    );

    let cmd = format!("powershell -NoProfile -Command \"{}\"", ps_script);

    let out = Command::new("ssh")
        .args([
            "-F", "/dev/null",
            "-o", "ConnectTimeout=8",
            "-o", "BatchMode=yes",
            "-o", "StrictHostKeyChecking=no",
            "-o", "UserKnownHostsFile=/dev/null",
            "-i", "/root/.ssh/server-ia-raspberrypi",
            "-l", "User",
            host,
            &cmd,
        ])
        .output()
        .await;

    if let Ok(o) = out {
        if o.status.success() {
            s.online = true;
            let text = String::from_utf8_lossy(&o.stdout);
            let kv = parse_kv(&text);

            // Windows CPU load is a percentage (0-100), normalize to 0-8 scale like Linux load
            if let Some(pct) = kv.get("LOAD").and_then(|v| v.parse::<f64>().ok()) {
                s.cpu_load1 = Some(round2(pct));
            }

            s.uptime_secs = kv.get("UPTIME").and_then(|v| v.parse().ok());

            // Memory in KB (WMI returns KB)
            if let (Some(tot), Some(avail)) = (
                kv.get("MEM_TOTAL").and_then(|v| v.parse::<u64>().ok()),
                kv.get("MEM_AVAIL").and_then(|v| v.parse::<u64>().ok()),
            ) {
                if tot > 0 {
                    let used = tot - avail;
                    s.memory = Some(MemInfo {
                        total_gb: round2(tot as f64 / 1_048_576.0),
                        used_gb: round2(used as f64 / 1_048_576.0),
                        used_pct: round1(used as f64 / tot as f64 * 100.0),
                    });
                }
            }

            // Disk in KB
            if let (Some(tot_kb), Some(used_kb)) = (
                kv.get("DISK_TOT").and_then(|v| v.parse::<u64>().ok()),
                kv.get("DISK_USED").and_then(|v| v.parse::<u64>().ok()),
            ) {
                if tot_kb > 0 {
                    s.disks.push(DiskInfo {
                        mount: "C:".to_string(),
                        total_gb: round1(tot_kb as f64 / 1_048_576.0),
                        used_gb: round1(used_kb as f64 / 1_048_576.0),
                        used_pct: round1(used_kb as f64 / tot_kb as f64 * 100.0),
                    });
                }
            }
        }
    }

    s
}

async fn get_docker_stats() -> Vec<ContainerStatus> {
    // Container list
    let ps = Command::new("docker")
        .args([
            "ps", "-a",
            "--format", "{{.Names}}|{{.Image}}|{{.State}}|{{.Status}}",
            "--no-trunc",
        ])
        .output()
        .await;

    let Ok(ps_out) = ps else { return vec![] };
    let ps_str = String::from_utf8_lossy(&ps_out.stdout);

    let mut containers: Vec<ContainerStatus> = ps_str
        .lines()
        .filter(|l| !l.is_empty())
        .map(|line| {
            let p: Vec<&str> = line.splitn(4, '|').collect();
            ContainerStatus {
                name: p.first().unwrap_or(&"").to_string(),
                image: p.get(1).unwrap_or(&"").to_string(),
                state: p.get(2).unwrap_or(&"").to_string(),
                status: p.get(3).unwrap_or(&"").to_string(),
                cpu_pct: "—".to_string(),
                mem_usage: "—".to_string(),
                mem_pct: "—".to_string(),
            }
        })
        .collect();

    if containers.is_empty() {
        return containers;
    }

    // Stats for running containers only
    let stats = Command::new("docker")
        .args([
            "stats", "--no-stream",
            "--format", "{{.Name}}|{{.CPUPerc}}|{{.MemUsage}}|{{.MemPerc}}",
        ])
        .output()
        .await;

    if let Ok(stats_out) = stats {
        let stats_str = String::from_utf8_lossy(&stats_out.stdout);
        let mut map: HashMap<String, (String, String, String)> = HashMap::new();
        for line in stats_str.lines().filter(|l| !l.is_empty()) {
            let p: Vec<&str> = line.splitn(4, '|').collect();
            if p.len() == 4 {
                map.insert(p[0].to_string(), (p[1].to_string(), p[2].to_string(), p[3].to_string()));
            }
        }
        for c in &mut containers {
            if let Some((cpu, mem, mem_pct)) = map.get(&c.name) {
                c.cpu_pct = cpu.clone();
                c.mem_usage = mem.clone();
                c.mem_pct = mem_pct.clone();
            }
        }
    }

    // Sort: running first, then by name
    containers.sort_by(|a, b| {
        let rank = |s: &str| if s == "running" { 0 } else { 1 };
        rank(&a.state).cmp(&rank(&b.state)).then(a.name.cmp(&b.name))
    });

    containers
}

async fn get_systemd_services() -> Vec<ServiceStatus> {
    let defs = [
        ("alfred", "Bot Telegram personnel"),
    ];

    // We run inside Docker — query the host via SSH (host.docker.internal)
    let host = "host.docker.internal";
    let mut result = vec![];
    for (name, desc) in &defs {
        let cmd = format!("systemctl is-active {}.service", name);
        let out = Command::new("ssh")
            .args([
                "-o", "ConnectTimeout=3",
                "-o", "BatchMode=yes",
                "-o", "StrictHostKeyChecking=no",
                &format!("raphael56@{}", host),
                &cmd,
            ])
            .output()
            .await;
        let active = out
            .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "active")
            .unwrap_or(false);
        result.push(ServiceStatus {
            name: name.to_string(),
            active,
            description: desc.to_string(),
        });
    }
    result
}

// --- helpers ---

async fn disk_via_df(mount: &str) -> Option<DiskInfo> {
    let out = Command::new("df").args(["-k", mount]).output().await.ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    let line = s.lines().nth(1)?;
    let p: Vec<&str> = line.split_whitespace().collect();
    if p.len() >= 5 {
        let tot = p[1].parse::<u64>().ok()?;
        let used = p[2].parse::<u64>().ok()?;
        if tot == 0 { return None; }
        Some(DiskInfo {
            mount: mount.to_string(),
            total_gb: round1(tot as f64 / 1_048_576.0),
            used_gb: round1(used as f64 / 1_048_576.0),
            used_pct: round1(used as f64 / tot as f64 * 100.0),
        })
    } else {
        None
    }
}

fn parse_meminfo(raw: &str) -> HashMap<&str, u64> {
    let mut m = HashMap::new();
    for line in raw.lines() {
        let mut parts = line.split_whitespace();
        if let (Some(k), Some(v)) = (parts.next(), parts.next()) {
            if let Ok(n) = v.parse::<u64>() {
                m.insert(k.trim_end_matches(':'), n);
            }
        }
    }
    m
}

fn parse_kv<'a>(text: &'a str) -> HashMap<&'a str, &'a str> {
    let mut m = HashMap::new();
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            m.insert(k.trim(), v.trim());
        }
    }
    m
}

fn round1(v: f64) -> f64 { (v * 10.0).round() / 10.0 }
fn round2(v: f64) -> f64 { (v * 100.0).round() / 100.0 }
