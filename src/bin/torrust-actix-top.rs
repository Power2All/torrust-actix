//! `torrust-actix-top`: a live console monitor for torrust-actix trackers.
//!
//! Without `--url` or `--config` it finds the trackers running on this system, reads each one's
//! `config.toml` (and the `TRACKER__API_KEY` / `API_<n>_*` overrides in its environment) for the
//! API address and key, and connects to the only one, or lists them to choose from. It polls
//! `/stats` and, for a local tracker, the process's CPU and memory, and draws them as charts.

use clap::Parser;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::symbols;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, List, ListItem, ListState, Paragraph, Sparkline};
use ratatui::{DefaultTerminal, Frame};
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use torrust_actix::config::structs::configuration::Configuration;

#[derive(Parser)]
#[command(name = "torrust-actix-top", version, about = "Live console monitor for torrust-actix trackers")]
struct Cli {
    /// A tracker API to read, e.g. http://203.0.113.10:8080 (repeatable). Without --url or
    /// --config, it finds the trackers running on this system.
    #[arg(short, long)]
    url: Vec<String>,
    /// A tracker's config.toml to take the API address and key from (repeatable).
    #[arg(short, long)]
    config: Vec<String>,
    /// The API key for --url. Default: the TORRUST_ACTIX_API_KEY environment variable, which,
    /// unlike this option, other users cannot see in the process list.
    #[arg(short, long)]
    token: Option<String>,
    /// Milliseconds between updates, 250 to 60000. `+` and `-` change it while running.
    #[arg(short, long, default_value_t = 1000)]
    refresh: u64,
    /// Accept any TLS certificate from a --url server.
    #[arg(long)]
    insecure: bool,
    /// Draw with plain ASCII, for consoles whose font has no box-drawing characters.
    #[arg(long)]
    ascii: bool,
}

const MIN_REFRESH: u64 = 250;
const MAX_REFRESH: u64 = 60_000;
const HISTORY: usize = 1024;

/// A tracker to read: where its API is, or why it cannot be read.
#[derive(Clone, Debug, PartialEq)]
struct Server {
    label: String,
    url: String,
    token: String,
    pid: Option<Pid>,
    /// Skip certificate checks: a local tracker's certificate names its public host, not 127.0.0.1.
    insecure: bool,
    problem: Option<String>,
}

impl Server {
    fn unusable(label: String, pid: Option<Pid>, problem: String) -> Self {
        Self { label, url: String::new(), token: String::new(), pid, insecure: false, problem: Some(problem) }
    }
}

type Stats = HashMap<String, i64>;

struct Sample {
    at: Instant,
    stats: Result<Stats, String>,
    /// CPU (percent of one core) and resident memory (bytes); `None` when not local or gone.
    process: Option<(f32, u64)>,
}

// The `/stats` counters each chart adds up. Missing ones (an older tracker) count as 0.
const ANNOUNCES: &[&str] = &["tcp4_announces_handled", "tcp6_announces_handled", "udp4_announces_handled", "udp6_announces_handled"];
const SCRAPES: &[&str] = &["tcp4_scrapes_handled", "tcp6_scrapes_handled", "udp4_scrapes_handled", "udp6_scrapes_handled"];
const CONNECTIONS: &[&str] = &["tcp4_connections_handled", "tcp6_connections_handled", "udp4_connections_handled", "udp6_connections_handled"];
const ERRORS: &[&str] = &[
    "tcp4_failure", "tcp6_failure", "tcp4_not_found", "tcp6_not_found", "udp4_bad_request", "udp6_bad_request",
    "udp4_invalid_request", "udp6_invalid_request", "udp_queue_dropped",
];
const RATES: [&[&str]; 4] = [ANNOUNCES, SCRAPES, CONNECTIONS, ERRORS];
const CPU: usize = 4;
const MEMORY: usize = 5;

fn get(stats: &Stats, key: &str) -> i64 {
    stats.get(key).copied().unwrap_or(0)
}

fn sum(stats: &Stats, keys: &[&str]) -> i64 {
    keys.iter().map(|key| get(stats, key)).sum()
}

/// Per second between two samples; 0 when the counters went down (the tracker restarted).
fn rate(previous: &Stats, current: &Stats, keys: &[&str], seconds: f64) -> u64 {
    let delta = (sum(current, keys) - sum(previous, keys)).max(0);
    (delta as f64 / seconds.max(0.001)).round() as u64
}

#[derive(Default)]
struct Monitor {
    last: Option<(Instant, Stats)>,
    error: Option<String>,
    process: Option<(f32, u64)>,
    history: [VecDeque<u64>; 6],
}

impl Monitor {
    fn record(&mut self, series: usize, value: u64) {
        let history = &mut self.history[series];
        if history.len() == HISTORY {
            history.pop_front();
        }
        history.push_back(value);
    }

    fn push(&mut self, sample: Sample) {
        self.process = sample.process;
        if let Some((cpu, memory)) = sample.process {
            self.record(CPU, cpu.round() as u64);
            self.record(MEMORY, memory);
        }
        match sample.stats {
            Err(error) => self.error = Some(error),
            Ok(stats) => {
                self.error = None;
                if let Some((at, previous)) = &self.last {
                    let seconds = sample.at.duration_since(*at).as_secs_f64();
                    let rates = RATES.map(|keys| rate(previous, &stats, keys, seconds));
                    for (series, value) in rates.into_iter().enumerate() {
                        self.record(series, value);
                    }
                }
                self.last = Some((sample.at, stats));
            }
        }
    }

    fn latest(&self, series: usize) -> u64 {
        self.history[series].back().copied().unwrap_or(0)
    }
}

// ---- Finding the trackers ----

fn flag(value: Option<String>, default: bool) -> bool {
    match value.map(|v| v.to_ascii_lowercase()).as_deref() {
        Some("true" | "1" | "yes" | "on") => true,
        Some("false" | "0" | "no" | "off") => false,
        _ => default,
    }
}

/// The URL that reaches an API bound to `bind`: a wildcard address is reached on loopback.
fn local_url(bind: &str, ssl: bool) -> Option<String> {
    let mut address: SocketAddr = bind.parse().ok()?;
    if address.ip().is_unspecified() {
        address.set_ip(match address.ip() {
            IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::LOCALHOST),
        });
    }
    Some(format!("{}://{address}", if ssl { "https" } else { "http" }))
}

/// The tracker's API as `config` and its environment (`env`) set it: the first enabled
/// `[[api_server]]`, plain HTTP before HTTPS, with the same overrides the tracker applies.
fn server_from_config(config: &Configuration, env: impl Fn(&str) -> Option<String>, label: String, pid: Option<Pid>) -> Server {
    let token = env("TRACKER__API_KEY").unwrap_or_else(|| config.tracker_config.api_key.clone());
    let api = config.api_server.iter().enumerate()
        .map(|(index, block)| (
            flag(env(&format!("API_{index}_ENABLED")), block.enabled),
            flag(env(&format!("API_{index}_SSL")), block.ssl),
            env(&format!("API_{index}_BIND_ADDRESS")).unwrap_or_else(|| block.bind_address.clone()),
        ))
        .filter(|(enabled, ..)| *enabled)
        .min_by_key(|(_, ssl, _)| *ssl);
    match api {
        None => Server::unusable(label, pid, "no [[api_server]] is enabled".into()),
        Some((_, ssl, bind)) => match local_url(&bind, ssl) {
            None => Server::unusable(label, pid, format!("cannot use api_server bind_address {bind:?}")),
            Some(url) => Server { label, url, token, pid, insecure: true, problem: None },
        },
    }
}

const MAX_CONFIG: u64 = 1 << 20;

/// Reads a `config.toml` of at most 1 MiB, and only a regular file: run as root, this reads files
/// in other users' folders, where `config.toml` could be a link to `/dev/zero` or a pipe.
// ponytail: a file swapped for a pipe between the check and the open can still stall the scan.
fn read_config(path: &Path) -> Result<Configuration, String> {
    if !std::fs::metadata(path).map_err(|e| e.to_string())?.is_file() {
        return Err("not a regular file".into());
    }
    let mut data = Vec::new();
    std::fs::File::open(path).and_then(|file| file.take(MAX_CONFIG + 1).read_to_end(&mut data)).map_err(|e| e.to_string())?;
    if data.len() as u64 > MAX_CONFIG {
        return Err("larger than 1 MiB".into());
    }
    Configuration::load(&data).map_err(|e| e.message().to_string())
}

fn server_from_file(path: &Path, env: impl Fn(&str) -> Option<String>, label: String, pid: Option<Pid>) -> Server {
    match read_config(path) {
        Ok(config) => server_from_config(&config, env, label, pid),
        Err(error) => Server::unusable(label, pid, format!("cannot read {}: {error}", path.display())),
    }
}

/// The tracker binary, under any name it is released as (`torrust-actix-4.3.0-linux`), but not
/// this tool, which Linux reports as `torrust-actix-t` when it cannot read the full name.
fn is_tracker(name: &str) -> bool {
    name.starts_with("torrust-actix") && !name.starts_with("torrust-actix-t")
}

fn discover() -> Vec<Server> {
    let Ok(mut system) = System::new() else { return Vec::new() };
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().without_tasks().with_exe(UpdateKind::OnlyIfNotSet));
    let own = sysinfo::get_current_pid().ok();
    let trackers: Vec<Pid> = system.processes().values()
        .filter(|process| Some(process.pid()) != own && process.thread_kind().is_none())
        .filter(|process| is_tracker(&process.exe().and_then(Path::file_stem).unwrap_or(process.name()).to_string_lossy()))
        .map(sysinfo::Process::pid)
        .collect();
    // The folder and environment of the trackers only: other processes' environments hold their
    // secrets, every user's when this runs as root.
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&trackers),
        true,
        ProcessRefreshKind::nothing().without_tasks().with_cwd(UpdateKind::OnlyIfNotSet).with_environ(UpdateKind::OnlyIfNotSet),
    );
    let mut servers: Vec<Server> = trackers.iter().filter_map(|pid| system.process(*pid))
        .map(|process| {
            let label = format!("pid {}", process.pid());
            let Some(cwd) = process.cwd() else {
                return Server::unusable(label, Some(process.pid()), "cannot see its folder: run as its user, or pass --config".into());
            };
            let environ = process.environ();
            let env = |key: &str| environ.iter().find_map(|pair| {
                pair.to_str()?.strip_prefix(key)?.strip_prefix('=').map(str::to_string)
            });
            server_from_file(&cwd.join("config.toml"), env, format!("{label} in {}", cwd.display()), Some(process.pid()))
        })
        .collect();
    servers.sort_by_key(|server| server.pid);
    servers
}

fn explicit_servers(cli: &Cli) -> Vec<Server> {
    let token = cli.token.clone().or_else(|| std::env::var("TORRUST_ACTIX_API_KEY").ok()).unwrap_or_default();
    let urls = cli.url.iter().map(|url| {
        let url = url.trim_end_matches('/');
        let url = if url.contains("://") { url.to_string() } else { format!("http://{url}") };
        Server { label: url.clone(), url, token: token.clone(), pid: None, insecure: cli.insecure, problem: None }
    });
    // A config may come from another machine and name a remote address: only trackers found
    // running here skip the certificate check, unless --insecure says so.
    let configs = cli.config.iter()
        .map(|path| Server { insecure: cli.insecure, ..server_from_file(Path::new(path), |_| None, path.clone(), None) });
    urls.chain(configs).collect()
}

// ---- Polling ----

/// The innermost cause, e.g. "Connection refused (os error 111)" rather than reqwest's
/// "error sending request for url (...)".
fn cause(error: &dyn std::error::Error) -> String {
    let mut error = error;
    while let Some(source) = error.source() {
        error = source;
    }
    error.to_string()
}

/// `/stats` is about 3 KiB; a server that sends more is not one to hold in memory.
const MAX_ANSWER: u64 = 1 << 20;

fn fetch(client: &reqwest::blocking::Client, server: &Server) -> Result<Stats, String> {
    let response = client.get(format!("{}/stats", server.url)).bearer_auth(&server.token).send().map_err(|e| cause(&e))?;
    let status = response.status();
    let mut data = Vec::new();
    response.take(MAX_ANSWER + 1).read_to_end(&mut data).map_err(|e| cause(&e))?;
    if data.len() as u64 > MAX_ANSWER {
        return Err(format!("{}: the answer is larger than 1 MiB", status.as_u16()));
    }
    let body: serde_json::Value = serde_json::from_slice(&data).map_err(|e| format!("{}: {e}", status.as_u16()))?;
    if !status.is_success() {
        return Err(format!("{}: {}", status.as_u16(), body["status"].as_str().unwrap_or("error")));
    }
    let object = body.as_object().ok_or("the answer is not a statistics object")?;
    Ok(object.iter()
        .filter_map(|(key, value)| Some((key.clone(), value.as_i64().or_else(|| value.as_bool().map(i64::from))?)))
        .collect())
}

/// Polls `server` on its own thread, so a slow answer never holds up keys or redraws. The
/// thread ends when the receiver is dropped.
fn spawn_poller(server: Server, refresh: Arc<AtomicU64>) -> Receiver<Sample> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(5))
            .danger_accept_invalid_certs(server.insecure)
            .build();
        let mut system = System::new().ok();
        loop {
            let stats = match &client {
                Ok(client) => fetch(client, &server),
                Err(error) => Err(cause(error)),
            };
            let process = server.pid.zip(system.as_mut()).and_then(|(pid, system)| {
                system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, ProcessRefreshKind::nothing().without_tasks().with_cpu().with_memory());
                system.process(pid).map(|process| (process.cpu_usage(), process.memory()))
            });
            if sender.send(Sample { at: Instant::now(), stats, process }).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(refresh.load(Ordering::Relaxed)));
        }
    });
    receiver
}

// ---- Formatting ----

fn grouped(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    if value < 0 { format!("-{out}") } else { out }
}

fn compact(value: u64) -> String {
    match value {
        0..10_000 => value.to_string(),
        10_000..10_000_000 => format!("{:.1}K", value as f64 / 1e3),
        10_000_000..10_000_000_000 => format!("{:.1}M", value as f64 / 1e6),
        _ => format!("{:.1}G", value as f64 / 1e9),
    }
}

fn bytes(value: u64) -> String {
    let mut size = value as f64;
    for unit in ["B", "KiB", "MiB", "GiB"] {
        if size < 1024.0 {
            return format!("{size:.1} {unit}");
        }
        size /= 1024.0;
    }
    format!("{size:.1} TiB")
}

fn uptime(seconds: i64) -> String {
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    let clock = format!("{:02}:{:02}:{:02}", rest / 3600, rest % 3600 / 60, rest % 60);
    if days > 0 { format!("{days}d {clock}") } else { clock }
}

// ---- Drawing ----

const ASCII_BORDER: symbols::border::Set = symbols::border::Set {
    top_left: "+", top_right: "+", bottom_left: "+", bottom_right: "+",
    vertical_left: "|", vertical_right: "|", horizontal_top: "-", horizontal_bottom: "-",
};
const ASCII_BARS: symbols::bar::Set = symbols::bar::Set {
    full: "#", seven_eighths: "#", three_quarters: "=", five_eighths: "=", half: "-",
    three_eighths: "-", one_quarter: ".", one_eighth: ".", empty: " ",
};

struct App {
    servers: Vec<Server>,
    list: ListState,
    current: Option<usize>,
    monitor: Monitor,
    receiver: Option<Receiver<Sample>>,
    refresh: Arc<AtomicU64>,
    ascii: bool,
    discovered: bool,
}

impl App {
    fn new(servers: Vec<Server>, refresh: u64, ascii: bool, discovered: bool) -> Self {
        let mut app = Self {
            servers, list: ListState::default().with_selected(Some(0)), current: None, monitor: Monitor::default(),
            receiver: None, refresh: Arc::new(AtomicU64::new(refresh.clamp(MIN_REFRESH, MAX_REFRESH))), ascii, discovered,
        };
        if app.servers.len() == 1 {
            app.open(0);
        }
        app
    }

    fn open(&mut self, index: usize) {
        let Some(server) = self.servers.get(index).filter(|server| server.problem.is_none()) else { return };
        self.receiver = Some(spawn_poller(server.clone(), Arc::clone(&self.refresh)));
        self.monitor = Monitor::default();
        self.current = Some(index);
    }

    /// Handles a key; `false` quits.
    fn key(&mut self, key: KeyEvent) -> bool {
        if key.code == KeyCode::Char('q') || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL)) {
            return false;
        }
        let refresh = self.refresh.load(Ordering::Relaxed);
        match (self.current.is_some(), key.code) {
            (true, KeyCode::Char('s') | KeyCode::Esc) => {
                self.current = None;
                self.receiver = None;
            }
            (true, KeyCode::Char('+' | '=')) => self.refresh.store((refresh * 2).min(MAX_REFRESH), Ordering::Relaxed),
            (true, KeyCode::Char('-')) => self.refresh.store((refresh / 2).max(MIN_REFRESH), Ordering::Relaxed),
            (false, KeyCode::Up | KeyCode::Char('k')) => self.list.select_previous(),
            (false, KeyCode::Down | KeyCode::Char('j')) => self.list.select_next(),
            (false, KeyCode::Enter) => self.open(self.list.selected().unwrap_or(0).min(self.servers.len().saturating_sub(1))),
            (false, KeyCode::Char('r')) if self.discovered => self.servers = discover(),
            (false, KeyCode::Esc) => return false,
            _ => {}
        }
        true
    }

    fn block<'a>(&self, title: impl Into<Line<'a>>) -> Block<'a> {
        let block = Block::bordered().title(title.into().bold());
        if self.ascii { block.border_set(ASCII_BORDER) } else { block.border_type(BorderType::Rounded) }
    }

    /// A history chart that scrolls in from the right, like btop's, scaled to its highest value
    /// or to `floor`, whichever is higher.
    fn chart(&self, frame: &mut Frame, area: Rect, title: String, series: usize, color: Color, floor: u64) {
        let block = self.block(title);
        let width = block.inner(area).width as usize;
        let history = &self.monitor.history[series];
        let shown = history.len().min(width);
        let points: Vec<Option<u64>> = std::iter::repeat_n(None, width - shown)
            .chain(history.iter().skip(history.len() - shown).map(|value| Some(*value)))
            .collect();
        let peak = history.iter().max().copied().unwrap_or(0);
        let mut sparkline = Sparkline::default().block(block).data(&points).max(peak.max(floor)).style(Style::new().fg(color));
        if self.ascii {
            sparkline = sparkline.bar_set(ASCII_BARS);
        }
        frame.render_widget(sparkline, area);
    }

    fn rate_chart(&self, frame: &mut Frame, area: Rect, name: &str, series: usize, color: Color) {
        let peak = self.monitor.history[series].iter().max().copied().unwrap_or(0);
        let title = format!(" {name}/s {}  peak {} ", compact(self.monitor.latest(series)), compact(peak));
        self.chart(frame, area, title, series, color, 0);
    }

    fn table(&self, frame: &mut Frame, area: Rect, title: &str, rows: &[(&str, String)]) {
        let width = self.block("").inner(area).width as usize;
        let lines: Vec<Line> = rows.iter().map(|(label, value)| {
            let gap = width.saturating_sub(label.len() + value.len());
            Line::from(vec![Span::raw(*label), Span::raw(" ".repeat(gap)), Span::raw(value.clone()).bold()])
        }).collect();
        frame.render_widget(Paragraph::new(lines).block(self.block(format!(" {title} "))), area);
    }

    fn draw(&mut self, frame: &mut Frame) {
        match self.current {
            None => self.draw_list(frame),
            Some(index) => self.draw_monitor(frame, index),
        }
    }

    fn draw_list(&mut self, frame: &mut Frame) {
        let items: Vec<ListItem> = self.servers.iter().map(|server| {
            let detail = match &server.problem {
                None => Span::raw(server.url.clone()).fg(Color::Cyan),
                Some(problem) => Span::raw(problem.clone()).fg(Color::Red),
            };
            ListItem::new(Line::from(vec![Span::raw(format!("{}  ", server.label)), detail]))
        }).collect();
        let keys = if self.discovered { " Up/Down choose, Enter open, r rescan, q quit " } else { " Up/Down choose, Enter open, q quit " };
        let list = List::new(items)
            .block(self.block(" torrust-actix trackers ").title_bottom(keys))
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
            .highlight_symbol("> ");
        frame.render_stateful_widget(list, frame.area(), &mut self.list);
    }

    fn draw_monitor(&self, frame: &mut Frame, index: usize) {
        let area = frame.area();
        if area.width < 60 || area.height < 20 {
            frame.render_widget(Paragraph::new(format!("Make the window at least 60x20 (it is {}x{}), or press q", area.width, area.height)), area);
            return;
        }
        let server = &self.servers[index];
        let empty = Stats::new();
        let stats = self.monitor.last.as_ref().map_or(&empty, |(_, stats)| stats);
        let [header, top, middle, bottom] = Layout::vertical([Constraint::Length(1), Constraint::Fill(3), Constraint::Fill(2), Constraint::Length(10)]).areas(area);

        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let mut spans = vec![
            Span::raw(" torrust-actix-top ").reversed(),
            Span::raw(format!(" {} ", server.label)).bold(),
        ];
        match (&self.monitor.error, &self.monitor.last) {
            (Some(error), _) => spans.push(Span::raw(format!(" ! {error} ")).fg(Color::Red).bold()),
            (None, None) => spans.push(Span::raw(" connecting... ").fg(Color::Yellow)),
            _ => {}
        }
        if get(stats, "started") > 0 {
            spans.push(Span::raw(format!(" up {} ", uptime(now - get(stats, "started")))));
        }
        spans.push(Span::raw(format!(" every {:.2}s ", self.refresh.load(Ordering::Relaxed) as f64 / 1000.0)));
        spans.push(Span::raw(" q quit  s servers  +/- interval ").dim());
        frame.render_widget(Line::from(spans), header);

        let [announces, process] = Layout::horizontal([Constraint::Fill(1), Constraint::Length(36)]).areas(top);
        self.rate_chart(frame, announces, "Announces", 0, Color::Green);
        match (server.pid, self.monitor.process) {
            (Some(_), Some((cpu, memory))) => {
                let [cpu_area, memory_area] = Layout::vertical([Constraint::Fill(1); 2]).areas(process);
                self.chart(frame, cpu_area, format!(" CPU {cpu:.0}% of one core "), CPU, Color::Magenta, 100);
                self.chart(frame, memory_area, format!(" Memory {} ", bytes(memory)), MEMORY, Color::Blue, 0);
            }
            (pid, _) => {
                let text = if pid.is_some() { "The process has exited." } else { "A remote tracker: its CPU and memory show when this runs on its system." };
                frame.render_widget(Paragraph::new(text).wrap(ratatui::widgets::Wrap { trim: true }).block(self.block(" Process ")), process);
            }
        }

        let [scrapes, connections, errors] = Layout::horizontal([Constraint::Fill(1); 3]).areas(middle);
        self.rate_chart(frame, scrapes, "Scrapes", 1, Color::Cyan);
        self.rate_chart(frame, connections, "Connections", 2, Color::Yellow);
        self.rate_chart(frame, errors, "Errors", 3, Color::Red);

        let [swarm, totals, queues] = Layout::horizontal([Constraint::Fill(1); 3]).areas(bottom);
        let value = |key: &str| grouped(get(stats, key));
        let list = |key: &str, enabled: &str| format!("{}{}", value(key), if get(stats, enabled) != 0 { " (on)" } else { "" });
        self.table(frame, swarm, "Swarm", &[
            ("Torrents", value("torrents")), ("Seeds", value("seeds")), ("Peers", value("peers")),
            ("Completed", value("completed")), ("Users", value("users")), ("Keys", list("keys", "keys_enabled")),
            ("Whitelist", list("whitelist", "whitelist_enabled")), ("Blacklist", list("blacklist", "blacklist_enabled")),
        ]);
        self.table(frame, totals, "Announces / scrapes", &[
            ("TCP IPv4", format!("{} / {}", value("tcp4_announces_handled"), value("tcp4_scrapes_handled"))),
            ("TCP IPv6", format!("{} / {}", value("tcp6_announces_handled"), value("tcp6_scrapes_handled"))),
            ("UDP IPv4", format!("{} / {}", value("udp4_announces_handled"), value("udp4_scrapes_handled"))),
            ("UDP IPv6", format!("{} / {}", value("udp6_announces_handled"), value("udp6_scrapes_handled"))),
            ("Connections", grouped(sum(stats, CONNECTIONS))),
            ("Errors", grouped(sum(stats, ERRORS))),
        ]);
        self.table(frame, queues, "Queues, DHT, cluster", &[
            ("UDP queue", value("udp_queue_len")), ("UDP dropped", value("udp_queue_dropped")),
            ("Torrents to save", value("torrents_updates")), ("Users to save", value("users_updates")),
            ("DHT nodes", value("dht_nodes")), ("DHT queries", value("dht_queries_handled")),
            ("Cluster links", value("ws_connections_active")),
        ]);
    }
}

fn run(terminal: &mut DefaultTerminal, app: &mut App) -> std::io::Result<()> {
    let mut dirty = true;
    loop {
        if let Some(receiver) = &app.receiver {
            while let Ok(sample) = receiver.try_recv() {
                app.monitor.push(sample);
                dirty = true;
            }
        }
        if dirty {
            terminal.draw(|frame| app.draw(frame))?;
            dirty = false;
        }
        if event::poll(Duration::from_millis(50))? {
            match event::read()? {
                // Windows reports key releases too.
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    if !app.key(key) {
                        return Ok(());
                    }
                    dirty = true;
                }
                Event::Resize(..) => dirty = true,
                _ => {}
            }
        }
    }
}

fn main() {
    let cli = Cli::parse();
    let discovered = cli.url.is_empty() && cli.config.is_empty();
    let servers = if discovered { discover() } else { explicit_servers(&cli) };
    if servers.is_empty() {
        eprintln!("No torrust-actix is running on this system. Pass --url http://host:port (with the API key in");
        eprintln!("TORRUST_ACTIX_API_KEY) or --config path/to/config.toml.");
        std::process::exit(1);
    }
    let mut app = App::new(servers, cli.refresh, cli.ascii, discovered);
    let mut terminal = ratatui::init();
    let result = run(&mut terminal, &mut app);
    ratatui::restore();
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn stats(pairs: &[(&str, i64)]) -> Stats {
        pairs.iter().map(|(key, value)| (key.to_string(), *value)).collect()
    }

    #[test]
    fn wildcard_binds_are_reached_on_loopback() {
        assert_eq!(local_url("0.0.0.0:8080", false).as_deref(), Some("http://127.0.0.1:8080"));
        assert_eq!(local_url("[::]:8443", true).as_deref(), Some("https://[::1]:8443"));
        assert_eq!(local_url("10.0.0.5:80", false).as_deref(), Some("http://10.0.0.5:80"));
        assert_eq!(local_url("localhost:80", false), None);
    }

    #[test]
    fn the_config_and_the_trackers_environment_give_the_api() {
        let mut config = Configuration::init();
        config.tracker_config.api_key = "from-file".into();
        config.api_server[0].bind_address = "0.0.0.0:9000".into();
        config.api_server[0].ssl = true;
        let mut plain = config.api_server[0].clone();
        plain.bind_address = "127.0.0.1:9001".into();
        plain.ssl = false;
        config.api_server.push(plain);
        let server = server_from_config(&config, |_| None, "t".into(), None);
        assert_eq!((server.url.as_str(), server.token.as_str()), ("http://127.0.0.1:9001", "from-file"), "plain HTTP first");

        let env = |key: &str| match key {
            "TRACKER__API_KEY" => Some("from-env".to_string()),
            "API_1_ENABLED" => Some("false".to_string()),
            _ => None,
        };
        let server = server_from_config(&config, env, "t".into(), None);
        assert_eq!((server.url.as_str(), server.token.as_str()), ("https://127.0.0.1:9000", "from-env"));

        config.api_server.iter_mut().for_each(|block| block.enabled = false);
        assert!(server_from_config(&config, |_| None, "t".into(), None).problem.is_some());
    }

    #[test]
    fn a_config_is_read_only_from_a_regular_file_of_at_most_a_mebibyte() {
        let folder = tempfile::tempdir().unwrap();
        let good = folder.path().join("config.toml");
        std::fs::write(&good, Configuration::generate_annotated_config(&Configuration::init())).unwrap();
        assert!(read_config(&good).is_ok());
        let big = folder.path().join("big.toml");
        std::fs::write(&big, vec![b'#'; (MAX_CONFIG + 1) as usize]).unwrap();
        assert_eq!(read_config(&big).err().as_deref(), Some("larger than 1 MiB"));
        #[cfg(unix)]
        {
            let link = folder.path().join("zero.toml");
            std::os::unix::fs::symlink("/dev/zero", &link).unwrap();
            assert_eq!(read_config(&link).err().as_deref(), Some("not a regular file"), "a link to /dev/zero would never end");
        }
    }

    #[test]
    fn only_a_tracker_found_here_skips_the_certificate_check() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        std::fs::write(&path, Configuration::generate_annotated_config(&Configuration::init())).unwrap();
        let path = path.to_string_lossy().to_string();
        let servers = |args: &[&str]| explicit_servers(&Cli::parse_from(["top"].iter().chain(args)));
        assert!(!servers(&["--config", &path])[0].insecure, "a config may name another machine");
        assert!(servers(&["--config", &path, "--insecure"])[0].insecure);
        assert!(!servers(&["--url", "203.0.113.10:8080"])[0].insecure);
        assert!(server_from_config(&Configuration::init(), |_| None, "pid 1".into(), None).insecure, "found running here");
    }

    /// Serves one HTTP answer with `status` and `body` on a local port.
    fn serve_once(status: &'static str, body: Vec<u8>) -> String {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let head = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        });
        format!("http://{address}")
    }

    #[test]
    fn the_answer_is_read_up_to_a_mebibyte() {
        let client = reqwest::blocking::Client::new();
        let server = |url: String| Server { label: String::new(), url, token: "k".into(), pid: None, insecure: false, problem: None };
        let stats = fetch(&client, &server(serve_once("200 OK", br#"{"seeds": 7, "keys_enabled": true, "version": "x"}"#.to_vec()))).unwrap();
        assert_eq!((get(&stats, "seeds"), get(&stats, "keys_enabled")), (7, 1));
        let refused = fetch(&client, &server(serve_once("400 Bad Request", br#"{"status": "invalid token"}"#.to_vec())));
        assert_eq!(refused.err().as_deref(), Some("400: invalid token"));
        let mut huge = b"{\"a\": \"".to_vec();
        huge.resize((MAX_ANSWER + 10) as usize, b'x');
        let error = fetch(&client, &server(serve_once("200 OK", huge))).unwrap_err();
        assert!(error.contains("larger than 1 MiB"), "{error}");
    }

    #[test]
    fn only_the_tracker_is_found() {
        assert!(is_tracker("torrust-actix"));
        assert!(is_tracker("torrust-actix-4.3.0-linux"));
        assert!(!is_tracker("torrust-actix-top"));
        assert!(!is_tracker("torrust-actix-t"));
        assert!(!is_tracker("bash"));
    }

    #[test]
    fn rates_are_per_second_and_survive_a_restart() {
        let before = stats(&[("udp4_announces_handled", 100), ("tcp4_announces_handled", 50)]);
        let after = stats(&[("udp4_announces_handled", 300), ("tcp4_announces_handled", 50)]);
        assert_eq!(rate(&before, &after, ANNOUNCES, 2.0), 100);
        assert_eq!(rate(&after, &before, ANNOUNCES, 2.0), 0, "a restarted tracker's counters went down");
    }

    #[test]
    fn numbers_read_easily() {
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(grouped(-1000), "-1,000");
        assert_eq!(grouped(999), "999");
        assert_eq!(compact(9_999), "9999");
        assert_eq!(compact(12_345), "12.3K");
        assert_eq!(bytes(150 * 1024 * 1024), "150.0 MiB");
        assert_eq!(uptime(90_061), "1d 01:01:01");
    }

    fn render(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        terminal.backend().buffer().content().iter().map(|cell| cell.symbol()).collect()
    }

    #[test]
    fn every_window_size_draws() {
        let server = Server { label: "pid 1".into(), url: "http://127.0.0.1:1".into(), token: String::new(), pid: Some(Pid::from_u32(1)), insecure: true, problem: None };
        for ascii in [false, true] {
            let mut app = App::new(vec![server.clone(), Server::unusable("pid 2".into(), None, "no access".into())], 1000, ascii, true);
            let start = Instant::now();
            for second in 0..1100u64 {
                let counters = stats(&[("udp4_announces_handled", (second * second) as i64), ("seeds", 7), ("started", 1)]);
                app.monitor.push(Sample { at: start + Duration::from_secs(second), stats: Ok(counters), process: Some((12.0, 1 << 27)) });
            }
            assert_eq!(app.monitor.history[0].len(), HISTORY, "the history is capped");
            assert!(render(&mut app, 80, 24).contains("pid 2"), "the list shows every tracker");
            app.current = Some(0);
            for (width, height) in [(1, 1), (59, 19), (60, 20), (80, 24), (250, 70)] {
                let screen = render(&mut app, width, height);
                if width >= 60 && height >= 20 {
                    assert!(screen.contains("Announces/s 2197"), "{width}x{height}");
                    assert!(screen.contains("128.0 MiB"));
                    assert_eq!(screen.is_ascii(), ascii, "--ascii draws only ASCII");
                } else {
                    assert!(screen.contains("Make the window") || width < 10);
                }
            }
        }
    }
}
