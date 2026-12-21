use std::fs;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

pub struct CavaProcess {
    child: Child,
    stdout: std::process::ChildStdout,
    buffer: Vec<u8>,
    latest: Vec<f32>,
    frame_seq: u64,
    config_path: PathBuf,
    pub bars: usize,
}

impl CavaProcess {
    pub fn spawn(
        cava_path: &str,
        bars: usize,
        framerate: u32,
        sensitivity: f32,
        input_method: &str,
        input_source: &str,
    ) -> Result<Self, String> {
        let runtime_dir = cava_runtime_dir();
        let _ = fs::create_dir_all(&runtime_dir);
        cleanup_stale_configs();
        let config_path = runtime_dir.join(format!("cava-{}.conf", std::process::id()));
        let bars = bars.clamp(1, 64);
        let cfg = format!(
            "[general]\n\
framerate = {framerate}\n\
bars = {bars}\n\
autosens = 1\n\
sensitivity = {sensitivity:.1}\n\
[lower_cutoff] = 60\n\
[input]\n\
method = {input_method}\n\
source = {input_source}\n\
[output]\n\
method = raw\n\
raw_target = /dev/stdout\n\
data_format = ascii\n\
bar_delimiter = 59\n\
frame_delimiter = 10\n\
ascii_max_range = 100\n",
        );
        {
            let mut f = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&config_path)
                .map_err(|e| format!("cava config: {e}"))?;
            f.write_all(cfg.as_bytes())
                .map_err(|e| format!("cava config write: {e}"))?;
        }
        let mut child = Command::new(cava_path)
            .arg("-p")
            .arg(&config_path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("spawn {cava_path}: {e}"))?;
        let stdout = child.stdout.take().ok_or_else(|| "no cava stdout".to_string())?;
        set_nonblocking(stdout.as_raw_fd());
        Ok(Self {
            child,
            stdout,
            buffer: Vec::new(),
            latest: vec![0.0; bars],
            frame_seq: 0,
            config_path,
            bars,
        })
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        let fd = self.stdout.as_raw_fd();
        let mut tmp = [0u8; 4096];
        loop {
            let n = unsafe {
                libc::read(
                    fd,
                    tmp.as_mut_ptr() as *mut libc::c_void,
                    tmp.len(),
                )
            };
            if n > 0 {
                self.buffer.extend_from_slice(&tmp[..n as usize]);
                if self.buffer.len() > 256 * 1024 {
                    let keep = self.buffer.len() - 64 * 1024;
                    self.buffer.drain(..keep);
                }
            } else if n == 0 {
                break;
            } else {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::Interrupted
                {
                    break;
                }
                break;
            }
        }
        while let Some(pos) = self.buffer.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=pos).collect();
            let line = &line[..line.len().saturating_sub(1)];
            let line = std::str::from_utf8(line).unwrap_or("").trim_end_matches('\r');
            if line.is_empty() {
                continue;
            }
            let mut values = Vec::with_capacity(self.bars);
            for part in line.split(';') {
                let part = part.trim();
                if part.is_empty() {
                    continue;
                }
                let v: f32 = part.parse::<f32>().unwrap_or(0.0) / 100.0;
                values.push(v.clamp(0.0, 1.0));
                if values.len() >= self.bars {
                    break;
                }
            }
            if !values.is_empty() {
                values.resize(self.bars, 0.0);
                self.latest = values;
                self.frame_seq = self.frame_seq.wrapping_add(1);
                changed = true;
            }
        }
        changed
    }

    pub fn latest(&self) -> &[f32] {
        &self.latest
    }

    pub fn frame_seq(&self) -> u64 {
        self.frame_seq
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_file(&self.config_path);
    }
}

impl Drop for CavaProcess {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn cleanup_stale_configs() {
    let dir = cava_runtime_dir();
    let Ok(rd) = fs::read_dir(&dir) else {
        return;
    };
    let my_pid = std::process::id();
    for ent in rd.flatten() {
        let name = ent.file_name();
        let name = name.to_string_lossy();
        let Some(rest) = name.strip_prefix("cava-") else {
            continue;
        };
        let Some(pid_str) = rest.strip_suffix(".conf") else {
            continue;
        };
        let Ok(pid) = pid_str.parse::<u32>() else {
            continue;
        };
        if pid == my_pid {
            continue;
        }
        if !std::path::Path::new(&format!("/proc/{pid}")).exists() {
            let _ = fs::remove_file(ent.path());
        }
    }
}

fn cava_runtime_dir() -> PathBuf {
    if let Ok(p) = std::env::var("COSMIC_META_OSD_RUNTIME_DIR") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("cosmic-meta-osd");
        }
    }
    PathBuf::from(format!("/tmp/cosmic-meta-osd-{}", unsafe { libc::getuid() }))
}

fn set_nonblocking(fd: i32) {
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}
