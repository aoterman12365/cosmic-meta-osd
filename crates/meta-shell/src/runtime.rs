use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ConfigStat {
    ino: u64,
    size: u64,
    mtime: i64,
    mtime_ns: i64,
}

pub(super) fn config_stat(path: &Path) -> Option<ConfigStat> {
    let md = fs::metadata(path).ok()?;
    Some(ConfigStat {
        ino: md.ino(),
        size: md.size(),
        mtime: md.mtime(),
        mtime_ns: md.mtime_nsec(),
    })
}

impl App {
    pub(crate) fn reload_state_file(&mut self) -> bool {
        let text = match read_file_limited(&self.paths.state_path, 8 * 1024 * 1024) {
            Some(t) => t,
            None => {
                if self.state_loaded {
                    self.state_loaded = false;
                    self.state = RuntimeState::default();
                    return true;
                }
                return false;
            }
        };
        let Some(new_state) = crate::state::parse_state(&text) else {
            return false;
        };
        let changed = !self.state_loaded
            || self.state.meta_held != new_state.meta_held
            || self.state.fullscreen != new_state.fullscreen
            || self.state.workspaces != new_state.workspaces;
        self.state = new_state;
        self.state_loaded = true;
        if changed {
            self.bar_dirty = true;
        }
        changed
    }

    pub(crate) fn reload_template_if_changed(&mut self, force: bool) -> bool {
        let st = config_stat(&self.template_path);
        if !force && st == self.template_stat {
            return false;
        }
        self.template_stat = st;
        let parsed = if let Some(st_text) = read_file_limited(&self.template_path, 4 * 1024 * 1024) {
            match Template::parse(&st_text) {
                Ok(t) => Some(t),
                Err(e) => {
                    self.log(&format!("ui-template.json: {e}"));
                    None
                }
            }
        } else {
            Template::parse(include_str!("../../../examples/ui-template.json")).ok()
        };
        if let Some(t) = parsed {
            self.ui_template = Some(t);
            self.bar_dirty = true;
            self.hosted_dirty = true;
            self.redraw_pending = true;
            self.log(&format!("template loaded: {}", self.template_path.display()));
            return true;
        }
        false
    }

    fn mark_namespace_dirty(&mut self, ns: &str) {
        let (osd_dep, bar_dep, hosted_dep) = match self.ui_template.as_ref() {
            Some(template) => {
                let depends = |name: &str| {
                    template
                        .dependencies
                        .get(name)
                        .map(|deps| deps.iter().any(|d| d == ns))
                        .unwrap_or(false)
                };
                let bar_dep = ["bar.left", "bar.center", "bar.right"]
                    .iter()
                    .any(|name| depends(name));
                let hosted_dep = template
                    .hosted_surface_names()
                    .iter()
                    .any(|name| depends(name));
                (depends("osd"), bar_dep, hosted_dep)
            }
            None => (true, true, true),
        };
        if bar_dep {
            self.bar_dirty = true;
        }
        if hosted_dep {
            self.hosted_dirty = true;
        }
        if osd_dep && self.visible {
            self.redraw_pending = true;
        }
    }

    pub(crate) fn reload_data_namespace(&mut self, file_name: &str) -> bool {
        if !file_name.starts_with("data-") || !file_name.ends_with(".json") {
            return false;
        }
        let ns = &file_name[5..file_name.len() - 5];
        if ns.is_empty() {
            return false;
        }
        let path = self.paths.runtime_dir.join(file_name);
        match read_file_limited(&path, 8 * 1024 * 1024)
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        {
            Some(value) => self.data.insert(ns.to_string(), value),
            None => self.data.remove(ns),
        }
        self.mark_namespace_dirty(ns);
        true
    }

    pub(crate) fn reload_all_data(&mut self) {
        if let Ok(rd) = fs::read_dir(&self.paths.runtime_dir) {
            for ent in rd.flatten() {
                let name = ent.file_name().to_string_lossy().into_owned();
                if name.starts_with("data-") && name.ends_with(".json") {
                    self.reload_data_namespace(&name);
                }
            }
        }
    }

    pub(crate) fn update_local_data(&mut self) -> bool {
        let hm = format_local_hm();
        if hm == self.local_hm {
            return false;
        }
        self.local_hm = hm.clone();
        self.data
            .insert("local", serde_json::json!({ "hm": hm }));
        self.mark_namespace_dirty("local");
        true
    }

    pub(crate) fn surface_spec(&self, name: &str) -> Option<UiSpec> {
        let template = self.ui_template.as_ref()?;
        match template.surface_spec(name, &self.data) {
            Ok(spec) => spec,
            Err(e) => {
                if self.verbose {
                    eprintln!("meta-shell: template surface {name}: {e}");
                }
                None
            }
        }
    }

    pub(crate) fn reload_theme_if_changed(&mut self, force: bool) -> bool {
        let st = config_stat(&self.theme_path);
        if !force && st == self.theme_stat {
            return false;
        }
        self.theme_stat = st;
        match Theme::load(&self.theme_path) {
            Ok(theme) => {
                self.ui_runtime = UiRuntime::new(theme);
                self.bar_dirty = true;
                self.hosted_dirty = true;
                self.osd_layout = None;
                self.redraw_pending = true;
                self.log(&format!("theme loaded: {}", self.theme_path.display()));
                true
            }
            Err(e) => {
                if st.is_some() {
                    self.log(&format!("theme load failed: {e}"));
                }
                false
            }
        }
    }

    pub(crate) fn check_config(&mut self, force: bool) -> bool {
        let st = config_stat(&self.paths.config_path);
        if !force && st == self.last_config_stat {
            return false;
        }
        self.last_config_stat = st;
        self.cfg = load_config(&self.paths.config_path);
        self.destroy_bar_surfaces();
        self.bar_dirty = true;
        self.log(&format!(
            "config reloaded: scale={:.2} bar={}",
            self.cfg.ui_scale, self.cfg.bar.enabled
        ));
        self.redraw_pending = true;
        true
    }

    pub(crate) fn setup_watch(&mut self) {
        if self.watch_wd >= 0 {
            return;
        }
        let md = match fs::metadata(&self.paths.runtime_dir) {
            Ok(m) if m.is_dir() => m,
            _ => return,
        };
        let _ = md;
        if let Ok(cpath) = CString::new(self.paths.runtime_dir.as_os_str().as_encoded_bytes()) {
            let mask = libc::IN_MOVED_TO
                | libc::IN_CLOSE_WRITE
                | libc::IN_CREATE
                | libc::IN_DELETE
                | libc::IN_DELETE_SELF
                | libc::IN_MOVE_SELF;
            let wd = unsafe { libc::inotify_add_watch(self.inotify_fd, cpath.as_ptr(), mask) };
            if wd >= 0 {
                self.watch_wd = wd;
                self.reload_state_file();
                self.reload_all_data();
                self.update_local_data();
            }
        }
    }

    pub(crate) fn process_inotify(&mut self) -> bool {
        if self.inotify_fd < 0 {
            return false;
        }
        let mut changed = false;
        let mut buf = [0u8; 8192];
        loop {
            let n = unsafe {
                libc::read(
                    self.inotify_fd,
                    buf.as_mut_ptr() as *mut libc::c_void,
                    buf.len(),
                )
            };
            if n <= 0 {
                break;
            }
            let n = n as usize;
            let mut off = 0usize;
            while off + std::mem::size_of::<libc::inotify_event>() <= n {
                let ev = unsafe {
                    std::ptr::read_unaligned(buf.as_ptr().add(off) as *const libc::inotify_event)
                };
                let rec_len = std::mem::size_of::<libc::inotify_event>() + ev.len as usize;
                off += rec_len;
                if ev.mask & libc::IN_Q_OVERFLOW != 0 {
                    let _ = self.reload_state_file();
                    self.reload_all_data();
                    changed = true;
                    continue;
                }
                if ev.mask & (libc::IN_DELETE_SELF | libc::IN_MOVE_SELF | libc::IN_IGNORED) != 0 {
                    if ev.wd == self.watch_wd {
                        self.watch_wd = -1;
                    }
                    changed |= self.reload_state_file();
                    continue;
                }
                if ev.len == 0 {
                    continue;
                }
                let name_ptr = unsafe { buf.as_ptr().add(off - ev.len as usize) };
                let name_bytes = unsafe { std::slice::from_raw_parts(name_ptr, ev.len as usize) };
                let name_bytes = &name_bytes[..name_bytes.iter().position(|b| *b == 0).unwrap_or(name_bytes.len())];
                let name = String::from_utf8_lossy(name_bytes);
                if name == "state.json" {
                    changed |= self.reload_state_file();
                } else if self.reload_data_namespace(&name) {
                    changed = true;
                }
            }
        }
        changed
    }

}
