//! A photo taken by the graphics card in a process of its own: this program, started again as its
//! command line's `render` on a copy of the design. On Windows the window draws through Direct3D
//! while the path tracer needs Vulkan, whose driver may take a process down; there it takes only
//! that process, and the photo is then taken by the processor instead.

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use solidcraft_engine::doc::Document;

use crate::SolveApp;

/// How often the process is looked at.
const LOOK: Duration = Duration::from_millis(150);

/// A photo larger than this is not one of ours.
const MAX_PHOTO: usize = 64 * 1024 * 1024;

/// What a photo's process has told.
#[derive(Debug, PartialEq)]
pub enum Told {
    /// How much of the photo is done, 0 to 1.
    Share(f32),
    /// The photo, as a PNG file's bytes.
    Done(Vec<u8>),
    Failed(String),
}

#[derive(Default)]
struct Running {
    child: Option<Child>,
    stopped: bool,
}

/// A photo being taken. Dropping it ends its process.
pub struct Apart {
    told: Receiver<Told>,
    running: Arc<Mutex<Running>>,
}

impl Apart {
    /// The next thing the process told, if any.
    pub fn next(&self) -> Option<Told> {
        self.told.try_recv().ok()
    }
}

impl Drop for Apart {
    fn drop(&mut self) {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        running.stopped = true;
        if let Some(child) = &mut running.child {
            // It may have ended by itself; the worker reaps it.
            let _ = child.kill();
        }
    }
}

/// Whether the graphics card may take this design's photo. In safe graphics mode it draws
/// nothing, and a linked design's file is looked for beside the design, not beside its copy.
pub fn possible(app: &SolveApp) -> bool {
    !cfg!(test) && !cfg!(target_os = "android") && crate::safe_graphics::path_tracer(app) && app.session.doc.links.is_empty()
}

/// Start taking the photo that `design`'s render setup `setup` describes.
pub fn start(design: Arc<Document>, setup: String) -> Result<Apart, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (tell, told) = channel();
    let running = Arc::new(Mutex::new(Running::default()));
    let theirs = running.clone();
    crate::worker::spawn("photo", move || {
        let folder = folder();
        let taken = take(&exe, &folder, &design, &setup, &theirs, &tell);
        let _ = std::fs::remove_dir_all(&folder);
        // The window may be gone by now.
        let _ = tell.send(taken.map_or_else(Told::Failed, Told::Done));
    })
    .map_err(|e| e.to_string())?;
    Ok(Apart { told, running })
}

/// A folder no other photo uses.
fn folder() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    std::env::temp_dir().join(format!("solidcraft-photo-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)))
}

fn take(exe: &Path, folder: &Path, design: &Document, setup: &str, running: &Mutex<Running>, tell: &Sender<Told>) -> Result<Vec<u8>, String> {
    let bytes = solidcraft_engine::io::write_design_container(design).map_err(|e| e.to_string())?;
    std::fs::create_dir(folder).map_err(|e| e.to_string())?;
    let (copy, photo) = (folder.join("photo.sc"), folder.join("photo.png"));
    std::fs::write(&copy, bytes).map_err(|e| e.to_string())?;

    let mut command = Command::new(exe);
    command.args(["--cli", "render"]).arg(&copy).args(["--setup", setup, "--progress", "--timeout", "3600", "--out"]).arg(&photo);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Below normal priority, so that the window stays quick.
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        command.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    }
    let lock = || running.lock().unwrap_or_else(PoisonError::into_inner);
    let said = {
        let mut running = lock();
        if running.stopped {
            return Err(String::new());
        }
        let mut child = command.spawn().map_err(|e| e.to_string())?;
        let said = child.stderr.take();
        running.child = Some(child);
        said
    };
    // What it says ends when it does; its last words say what went wrong.
    let mut last = String::new();
    if let Some(said) = said {
        for line in std::io::BufReader::new(said).lines().map_while(Result::ok) {
            match share(&line) {
                Some(share) => {
                    let _ = tell.send(Told::Share(share));
                }
                None if !line.trim().is_empty() => last = line,
                None => {}
            }
        }
    }
    let ended = loop {
        if let Some(child) = &mut lock().child {
            match child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        std::thread::sleep(LOOK);
    };
    if !ended {
        return Err(last);
    }
    solidcraft_engine::io::vfs::read(&photo.to_string_lossy(), MAX_PHOTO).map_err(|e| e.to_string())
}

/// The share done that a line of the process tells (`progress 3 16`), or `None` for another line.
fn share(line: &str) -> Option<f32> {
    let (done, total) = line.trim().strip_prefix("progress ")?.split_once(' ')?;
    let (done, total) = (done.parse::<u64>().ok()?, total.parse::<u64>().ok()?);
    Some((done as f32 / total.max(1) as f32).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_tells_the_share_done() {
        assert_eq!(share("progress 4 16"), Some(0.25));
        assert_eq!(share("progress 0 0"), Some(0.0));
        assert_eq!(share("progress 9 3\r"), Some(1.0));
        for other in ["", "progress", "progress 1", "progress x 2", "error: no adapter"] {
            assert_eq!(share(other), None, "{other}");
        }
    }

    /// The process here is this test program, which knows no such arguments: it ends with an error,
    /// and the photo with it, leaving no folder behind.
    #[test]
    fn a_process_that_fails_fails_the_photo_and_leaves_nothing_behind() {
        let folder = folder();
        let (tell, _told) = channel();
        let exe = std::env::current_exe().unwrap();
        let taken = take(&exe, &folder, &Document::default(), "Photo", &Mutex::default(), &tell);
        assert!(taken.is_err(), "{taken:?}");
        assert!(folder.join("photo.sc").exists());
        std::fs::remove_dir_all(&folder).unwrap();
        // One stopped before it began starts nothing.
        let stopped = Mutex::new(Running { stopped: true, child: None });
        assert_eq!(take(&exe, &folder, &Document::default(), "Photo", &stopped, &tell), Err(String::new()));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
