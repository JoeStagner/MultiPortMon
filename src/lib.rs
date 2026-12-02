use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread;
use std::time::{Duration, Instant};
use url::Url;

#[derive(Clone, Debug)]
pub struct Endpoint {
    pub address: String,
}

#[derive(Clone, Debug)]
pub struct CheckResult {
    pub address: String,
    pub success: bool,
    pub detail: String,
    pub diagnostic: bool,
    pub completed_at: chrono::DateTime<chrono::Local>,
}

pub struct Monitor {
    endpoints: Vec<Endpoint>,
    interval: Duration,
    receiver: Option<mpsc::Receiver<MonitorEvent>>,
    stopped: Option<Arc<AtomicBool>>,
    next_check: Option<Instant>,
}

enum MonitorEvent {
    CycleStarted(Instant),
    Result(CheckResult),
}

impl Monitor {
    pub fn new(endpoints: Vec<Endpoint>, seconds: u64) -> Self {
        Self {
            endpoints,
            interval: Duration::from_secs(seconds.max(1)),
            receiver: None,
            stopped: None,
            next_check: None,
        }
    }

    pub fn start(&mut self) {
        self.stop();
        let (sender, receiver) = mpsc::channel();
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&stopped);
        let endpoints = self.endpoints.clone();
        let interval = self.interval;
        thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let start = Instant::now();
                let _ = sender.send(MonitorEvent::CycleStarted(start));
                run_cycle(&endpoints, &stop, &mut |endpoint, diagnostic| {
                    let result = check(endpoint, diagnostic);
                    let success = result.success;
                    let _ = sender.send(MonitorEvent::Result(result));
                    success
                });
                while !stop.load(Ordering::Relaxed) && start.elapsed() < interval {
                    thread::sleep(
                        Duration::from_millis(100).min(interval.saturating_sub(start.elapsed())),
                    );
                }
            }
        });
        self.receiver = Some(receiver);
        self.stopped = Some(stopped);
    }

    pub fn stop(&mut self) {
        if let Some(stop) = self.stopped.take() {
            stop.store(true, Ordering::Relaxed);
        }
        self.receiver = None;
        self.next_check = None;
    }

    pub fn poll(&mut self) -> Vec<CheckResult> {
        let mut results = Vec::new();
        if let Some(receiver) = &self.receiver {
            for event in receiver.try_iter() {
                match event {
                    MonitorEvent::CycleStarted(start) => {
                        self.next_check = start.checked_add(self.interval);
                    }
                    MonitorEvent::Result(result) => results.push(result),
                }
            }
        }
        results
    }

    pub fn seconds_until_next_check(&self) -> Option<u64> {
        self.next_check.map(|next| {
            let remaining = next.saturating_duration_since(Instant::now());
            remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0)
        })
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop();
    }
}

fn host_port(address: &str) -> Result<(String, u16), String> {
    let input = address.trim();
    let url = Url::parse(
        if input.contains("://") {
            input.to_owned()
        } else {
            format!("tcp://{input}")
        }
        .as_str(),
    )
    .map_err(|error| error.to_string())?;
    let host = url
        .host_str()
        .ok_or("Missing host")?
        .trim_matches(['[', ']'])
        .to_owned();
    let port = url
        .port_or_known_default()
        .ok_or("Specify a port (or use an http/https URL)")?;
    Ok((host, port))
}

fn is_local(address: &str) -> bool {
    host_port(address).is_ok_and(|(host, _)| {
        host.eq_ignore_ascii_case("localhost")
            || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    })
}

fn check(endpoint: &Endpoint, diagnostic: bool) -> CheckResult {
    let start = Instant::now();
    let outcome = host_port(&endpoint.address).and_then(|(host, port)| {
        let addresses = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|error| format!("DNS: {error}"))?;
        let mut last_error = None;
        for address in addresses {
            match TcpStream::connect_timeout(&address, Duration::from_secs(2)) {
                Ok(_) => return Ok(()),
                Err(error) => last_error = Some(error.to_string()),
            }
        }
        Err(last_error.unwrap_or_else(|| "No addresses resolved".to_owned()))
    });
    CheckResult {
        address: endpoint.address.clone(),
        success: outcome.is_ok(),
        detail: match outcome {
            Ok(()) => format!("TCP connected in {} ms", start.elapsed().as_millis()),
            Err(error) => error,
        },
        diagnostic,
        completed_at: chrono::Local::now(),
    }
}

fn run_cycle(
    endpoints: &[Endpoint],
    stop: &AtomicBool,
    emit: &mut impl FnMut(&Endpoint, bool) -> bool,
) {
    for endpoint in endpoints
        .iter()
        .filter(|endpoint| is_local(&endpoint.address))
        .chain(
            endpoints
                .iter()
                .filter(|endpoint| !is_local(&endpoint.address)),
        )
    {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        if !emit(endpoint, false) && is_local(&endpoint.address) {
            for external in endpoints
                .iter()
                .filter(|endpoint| !is_local(&endpoint.address))
            {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                emit(external, true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countdown_tracks_cycle_events_and_clears_on_stop() {
        let mut monitor = Monitor::new(Vec::new(), 10);
        let (sender, receiver) = mpsc::channel();
        monitor.receiver = Some(receiver);
        assert_eq!(monitor.seconds_until_next_check(), None);

        sender
            .send(MonitorEvent::CycleStarted(
                Instant::now() - Duration::from_secs(20),
            ))
            .unwrap();
        assert!(monitor.poll().is_empty());
        assert_eq!(monitor.seconds_until_next_check(), Some(0));

        sender
            .send(MonitorEvent::CycleStarted(Instant::now()))
            .unwrap();
        monitor.poll();
        assert!(matches!(monitor.seconds_until_next_check(), Some(9..=10)));
        monitor.stop();
        assert_eq!(monitor.seconds_until_next_check(), None);
    }

    #[test]
    fn parses_addresses_and_loopback() {
        assert_eq!(
            host_port("localhost:8080").unwrap(),
            ("localhost".into(), 8080)
        );
        assert_eq!(
            host_port("https://example.com/path").unwrap(),
            ("example.com".into(), 443)
        );
        assert_eq!(host_port("[::1]:22").unwrap(), ("::1".into(), 22));
        assert!(is_local("127.0.0.2:80"));
        assert!(is_local("[::1]:22"));
        assert!(!is_local("https://example.com"));
        assert!(host_port("example.com").is_err());
    }

    #[test]
    fn failed_local_immediately_checks_all_external_endpoints() {
        let endpoints: Vec<_> = ["example.com:80", "localhost:1234", "example.org:443"]
            .into_iter()
            .map(|address| Endpoint {
                address: address.into(),
            })
            .collect();
        let mut calls = Vec::new();
        run_cycle(
            &endpoints,
            &AtomicBool::new(false),
            &mut |endpoint, diagnostic| {
                calls.push((endpoint.address.clone(), diagnostic));
                endpoint.address != "localhost:1234"
            },
        );
        assert_eq!(
            calls,
            [
                ("localhost:1234".into(), false),
                ("example.com:80".into(), true),
                ("example.org:443".into(), true),
                ("example.com:80".into(), false),
                ("example.org:443".into(), false)
            ]
        );
    }

    #[test]
    fn successful_local_does_not_trigger_diagnostics() {
        let endpoints = vec![
            Endpoint {
                address: "localhost:80".into(),
            },
            Endpoint {
                address: "example.com:80".into(),
            },
        ];
        let mut calls = Vec::new();
        run_cycle(&endpoints, &AtomicBool::new(false), &mut |_, diagnostic| {
            calls.push(diagnostic);
            true
        });
        assert_eq!(calls, [false, false]);
    }
}
