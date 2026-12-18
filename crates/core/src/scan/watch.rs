//! Watches the screenshots folders (one per Environment) and reports each new
//! screenshot once the game has finished writing it. Files already there when
//! watching starts are ignored. Idle cost is zero: the worker blocks on the OS
//! file events and only wakes on a timer while a new file is still being written.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Environment {
    Live,
    Ptu,
}

/// A file counts as written once its size has not changed for this long.
const SETTLE: Duration = Duration::from_millis(800);
const CHECK_EVERY: Duration = Duration::from_millis(250);

fn is_screenshot(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png"))
}

/// Stops watching when dropped.
pub struct ScreenshotWatcher {
    _watcher: RecommendedWatcher,
}

impl ScreenshotWatcher {
    /// `on_new` runs on a background thread, once per new screenshot.
    pub fn start(
        folders: &[(Environment, PathBuf)],
        on_new: impl Fn(Environment, PathBuf) + Send + 'static,
    ) -> notify::Result<Self> {
        let (tx, rx) = mpsc::channel::<PathBuf>();
        let mut watcher =
            notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                if let Ok(ev) = res
                    && matches!(ev.kind, EventKind::Create(_) | EventKind::Modify(_))
                {
                    for p in ev.paths.into_iter().filter(|p| is_screenshot(p)) {
                        let _ = tx.send(p);
                    }
                }
            })?;
        let mut envs = Vec::new();
        for (env, dir) in folders {
            // The game creates the folder on the first screenshot; watch only what exists.
            if dir.is_dir() {
                watcher.watch(dir, RecursiveMode::NonRecursive)?;
                envs.push((*env, dir.clone()));
            }
        }
        std::thread::Builder::new()
            .name("screenshot-watch".into())
            .spawn(move || worker(rx, envs, on_new))
            .map_err(|e| notify::Error::generic(&e.to_string()))?;
        Ok(Self { _watcher: watcher })
    }
}

fn worker(
    rx: mpsc::Receiver<PathBuf>,
    envs: Vec<(Environment, PathBuf)>,
    on_new: impl Fn(Environment, PathBuf),
) {
    // path -> (last size, when it last changed)
    let mut pending: HashMap<PathBuf, (u64, Instant)> = HashMap::new();
    let mut reported: HashSet<PathBuf> = HashSet::new();
    loop {
        let next = if pending.is_empty() {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            rx.recv_timeout(CHECK_EVERY)
        };
        match next {
            Ok(p) if !reported.contains(&p) => {
                pending.entry(p).or_insert((u64::MAX, Instant::now()));
            }
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let now = Instant::now();
        let mut done = Vec::new();
        for (p, (size, since)) in pending.iter_mut() {
            let Ok(meta) = std::fs::metadata(p) else {
                done.push((p.clone(), false)); // deleted or renamed away
                continue;
            };
            if meta.len() != *size {
                *size = meta.len();
                *since = now;
            } else if meta.len() > 0 && now.duration_since(*since) >= SETTLE {
                done.push((p.clone(), true));
            }
        }
        for (p, ok) in done {
            pending.remove(&p);
            if ok {
                let env = envs
                    .iter()
                    .find(|(_, dir)| p.parent() == Some(dir.as_path()))
                    .map(|(e, _)| *e);
                if let Some(env) = env {
                    reported.insert(p.clone());
                    on_new(env, p);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("uplink-watch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn reports_new_screenshots_once_written_and_ignores_the_rest() {
        let dir = temp_dir("new");
        std::fs::write(dir.join("old.jpg"), b"already there").unwrap();
        let (tx, rx) = mpsc::channel();
        let w = ScreenshotWatcher::start(&[(Environment::Live, dir.clone())], move |env, p| {
            tx.send((env, p)).unwrap();
        })
        .unwrap();

        std::fs::write(dir.join("notes.txt"), b"not an image").unwrap();
        // Written in two parts, like a game saving a large JPEG.
        let shot = dir.join("ScreenShot-1.jpg");
        let mut f = std::fs::File::create(&shot).unwrap();
        f.write_all(&[1; 1000]).unwrap();
        f.flush().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        f.write_all(&[2; 1000]).unwrap();
        drop(f);

        let (env, p) = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(env, Environment::Live);
        assert_eq!(p, shot);
        assert_eq!(
            std::fs::metadata(&p).unwrap().len(),
            2000,
            "reported only when complete"
        );
        assert!(
            rx.recv_timeout(Duration::from_secs(2)).is_err(),
            "reported once, nothing else"
        );
        drop(w);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_folders_are_skipped() {
        let missing = std::env::temp_dir().join("uplink-watch-definitely-missing");
        assert!(ScreenshotWatcher::start(&[(Environment::Ptu, missing)], |_, _| {}).is_ok());
    }
}
