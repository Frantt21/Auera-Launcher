use std::collections::HashMap;
use std::time::Instant;

use crate::model::Game;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResourceUsage {
    pub cpu_percent: f32,
    pub memory_bytes: u64,
}

pub struct ResourceSampler {
    #[cfg(target_os = "linux")]
    previous_ticks: HashMap<u32, u64>,
    last: Option<Instant>,
}

impl ResourceSampler {
    pub fn new() -> Self {
        Self {
            #[cfg(target_os = "linux")]
            previous_ticks: HashMap::new(),
            last: None,
        }
    }

    pub fn sample(&mut self, game: &Game, pid: Option<u32>) -> Option<ResourceUsage> {
        let mut pids = crate::service::game_processes(game);
        if pids.is_empty() {
            if let Some(pid) = pid {
                pids.push(pid);
            }
        }
        self.sample_pids(&pids)
    }

    #[cfg(target_os = "linux")]
    fn sample_pids(&mut self, pids: &[u32]) -> Option<ResourceUsage> {
        if pids.is_empty() {
            return None;
        }
        let now = Instant::now();
        let mut ticks = HashMap::new();
        let mut memory_kb = 0_u64;
        for pid in pids {
            let dir = std::path::PathBuf::from("/proc").join(pid.to_string());
            if let Ok(stat) = std::fs::read_to_string(dir.join("stat")) {
                if let Some(value) = parse_stat_ticks(&stat) {
                    ticks.insert(*pid, value);
                }
            }
            if let Ok(status) = std::fs::read_to_string(dir.join("status")) {
                if let Some(value) = parse_rss_kb(&status) {
                    memory_kb += value;
                }
            }
        }
        if ticks.is_empty() {
            return None;
        }
        let delta: u64 = ticks
            .iter()
            .filter_map(|(pid, value)| {
                self.previous_ticks
                    .get(pid)
                    .map(|previous| value.saturating_sub(*previous))
            })
            .sum();
        let elapsed = self
            .last
            .map(|last| now.duration_since(last).as_secs_f64());
        self.previous_ticks = ticks;
        self.last = Some(now);
        let cpu_percent = match elapsed {
            Some(elapsed) if elapsed > 0.05 => {
                let cores = std::thread::available_parallelism()
                    .map(|count| count.get())
                    .unwrap_or(1) as f64;
                (delta as f64 / (elapsed * 100.0 * cores) * 100.0).clamp(0.0, 100.0) as f32
            }
            _ => 0.0,
        };
        Some(ResourceUsage {
            cpu_percent,
            memory_bytes: memory_kb * 1024,
        })
    }

    #[cfg(not(target_os = "linux"))]
    fn sample_pids(&mut self, _pids: &[u32]) -> Option<ResourceUsage> {
        None
    }
}

#[cfg(target_os = "linux")]
fn parse_stat_ticks(stat: &str) -> Option<u64> {
    let close = stat.rfind(')')?;
    let rest = stat.get(close + 2..)?;
    let mut fields = rest.split_whitespace();
    let _state = fields.next()?;
    let _ppid = fields.next()?;
    // utime y stime son los campos 14 y 15 de /proc/<pid>/stat.
    let utime = fields.nth(9)?.parse::<u64>().ok()?;
    let stime = fields.next()?.parse::<u64>().ok()?;
    Some(utime + stime)
}

#[cfg(target_os = "linux")]
fn parse_rss_kb(status: &str) -> Option<u64> {
    status.lines().find_map(|line| {
        let rest = line.strip_prefix("VmRSS:")?;
        rest.split_whitespace().next()?.parse::<u64>().ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn lee_tiempos_de_cpu_de_proc_stat() {
        let stat = "1234 (Game (x64)) S 1 1234 1234 0 -1 4194304 10 0 0 0 15 5 0 0 20 0 1 0 100 0 0";
        assert_eq!(parse_stat_ticks(stat), Some(20));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn lee_memoria_residente_de_proc_status() {
        let status = "Name:\tgame\nVmPeak:\t 100000 kB\nVmRSS:\t  2048 kB\nThreads: 8\n";
        assert_eq!(parse_rss_kb(status), Some(2048));
    }

    #[test]
    fn sin_procesos_no_hay_uso() {
        let mut sampler = ResourceSampler::new();
        assert!(sampler.sample_pids(&[]).is_none());
    }
}
