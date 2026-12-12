//! A USP Service that publishes the gateway's CPU and memory.
//!
//! It registers `Device.X_CPECONTAINERS-IO_Metrics.` with the gateway's
//! USP Broker. A Controller then reads the figures through the gateway's
//! agent, sets how often they are taken, and subscribes to `Sample!` to
//! be sent each one. It is a sample: the smallest app whose settings and
//! output travel over the gateway's own management session.

mod metrics;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const INTERVAL_RANGE: std::ops::RangeInclusive<u64> = 1..=3600;

static SCHEMA: usp::service::Schema = usp::service::Schema {
    endpoint: "os::usp-metrics",
    root: "Device.X_CPECONTAINERS-IO_Metrics.",
    data_model_uri: "urn:cpecontainers-io:metrics-1-0-0",
    params: &[
        usp::service::Param {
            name: "Interval",
            ty: usp::UNSIGNED_INT,
            writable: true,
        },
        usp::service::Param {
            name: "Samples",
            ty: usp::UNSIGNED_INT,
            writable: false,
        },
        usp::service::Param {
            name: "CPUUsage",
            ty: usp::UNSIGNED_INT,
            writable: false,
        },
        usp::service::Param {
            name: "MemoryTotal",
            ty: usp::UNSIGNED_INT,
            writable: false,
        },
        usp::service::Param {
            name: "MemoryFree",
            ty: usp::UNSIGNED_INT,
            writable: false,
        },
        usp::service::Param {
            name: "MemoryAvailable",
            ty: usp::UNSIGNED_INT,
            writable: false,
        },
        usp::service::Param {
            name: "LoadAverage",
            ty: usp::STRING,
            writable: false,
        },
        usp::service::Param {
            name: "Uptime",
            ty: usp::UNSIGNED_INT,
            writable: false,
        },
    ],
    events: &[(
        "Sample!",
        &["CPUUsage", "MemoryFree", "MemoryAvailable", "LoadAverage"],
    )],
};

struct State {
    interval: u64,
    samples: u64,
    last: metrics::Sample,
}

impl State {
    /// The figures of the last sample by parameter name, without the ones
    /// that could not be read.
    fn figures(&self) -> Vec<(&'static str, String)> {
        let s = &self.last;
        [
            ("CPUUsage", s.cpu_usage.map(|v| v.to_string())),
            ("MemoryTotal", s.memory_total.map(|v| v.to_string())),
            ("MemoryFree", s.memory_free.map(|v| v.to_string())),
            ("MemoryAvailable", s.memory_available.map(|v| v.to_string())),
            ("LoadAverage", s.load_average.clone()),
            ("Uptime", s.uptime.map(|v| v.to_string())),
        ]
        .into_iter()
        .filter_map(|(k, v)| Some((k, v?)))
        .collect()
    }
}

impl usp::service::Model for State {
    fn values(&self) -> Vec<(&'static str, String)> {
        let mut v = vec![
            ("Interval", self.interval.to_string()),
            ("Samples", self.samples.to_string()),
        ];
        v.extend(self.figures());
        v
    }

    fn set(&mut self, settings: &[(String, String)]) -> Result<(), (String, String)> {
        let mut interval = self.interval;
        for (name, value) in settings {
            match name.as_str() {
                "Interval" => {
                    interval = value
                        .parse()
                        .ok()
                        .filter(|v| INTERVAL_RANGE.contains(v))
                        .ok_or_else(|| {
                            (name.clone(), "Interval is 1 to 3600 seconds".to_string())
                        })?;
                }
                _ => return Err((name.clone(), "parameter is not writable".to_string())),
            }
        }
        self.interval = interval;
        Ok(())
    }
}

fn line(state: &State) -> String {
    let fields: Vec<String> = state
        .figures()
        .into_iter()
        .map(|(k, v)| {
            if k == "LoadAverage" {
                format!(r#""{k}":"{v}""#)
            } else {
                format!(r#""{k}":{v}"#)
            }
        })
        .collect();
    format!(
        r#"{{"app":"usp-metrics","version":"{}",{}}}"#,
        env!("CARGO_PKG_VERSION"),
        fields.join(",")
    )
}

fn main() {
    let once = std::env::args().any(|a| a == "--once");
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let interval = match env("USP_METRICS_INTERVAL_SECONDS").map(|v| v.parse::<u64>()) {
        None => 60,
        Some(Ok(v)) if INTERVAL_RANGE.contains(&v) => v,
        Some(_) => {
            eprintln!("usp-metrics: USP_METRICS_INTERVAL_SECONDS is 1 to 3600");
            std::process::exit(2);
        }
    };
    let state = Arc::new(Mutex::new(State {
        interval,
        samples: 0,
        last: metrics::Sample::default(),
    }));
    let service =
        (!once).then(|| usp::service::start(&SCHEMA, state.clone(), env("USP_METRICS_SOCKET")));

    loop {
        let before = metrics::read_cpu();
        let started = Instant::now();
        // Slept a second at a time, so a Set of Interval takes effect
        // within the second and not at the end of an hour-long wait.
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let wanted = if once {
                1
            } else {
                state.lock().unwrap().interval
            };
            if started.elapsed().as_secs() >= wanted {
                break;
            }
        }
        let sample = metrics::sample(before, metrics::read_cpu());
        let (text, args) = {
            let mut s = state.lock().unwrap();
            s.last = sample;
            s.samples += 1;
            let wanted = SCHEMA.events[0].1;
            (
                line(&s),
                s.figures()
                    .into_iter()
                    .filter(|(k, _)| wanted.contains(k))
                    .collect::<Vec<_>>(),
            )
        };
        println!("{text}");
        match &service {
            Some(service) => service.event("Sample!", &args),
            None => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use usp::service::Model;

    fn state() -> State {
        State {
            interval: 60,
            samples: 0,
            last: metrics::Sample::default(),
        }
    }

    #[test]
    fn a_set_of_interval_is_checked_and_applied_whole() {
        let mut s = state();
        assert!(s.set(&[("Interval".into(), "5".into())]).is_ok());
        assert_eq!(s.interval, 5);
        assert_eq!(
            s.set(&[("Interval".into(), "0".into())]).unwrap_err().0,
            "Interval"
        );
        assert!(s
            .set(&[
                ("Interval".into(), "9".into()),
                ("CPUUsage".into(), "1".into())
            ])
            .is_err());
        assert_eq!(s.interval, 5);
    }

    #[test]
    fn a_figure_that_could_not_be_read_is_left_out() {
        let mut s = state();
        s.last.memory_free = Some(1024);
        let names: Vec<&str> = s.values().into_iter().map(|(k, _)| k).collect();
        assert_eq!(names, ["Interval", "Samples", "MemoryFree"]);
        assert!(line(&s).ends_with(r#""MemoryFree":1024}"#));
    }
}
