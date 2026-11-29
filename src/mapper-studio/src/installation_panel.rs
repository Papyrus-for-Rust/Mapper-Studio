use super::*;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

enum CacheReset {
    Waiting { root: PathBuf, requested: Instant },
    Running(JoinHandle<Result<mapper_studio::client_cache::Reset, String>>),
}

#[derive(Default)]
pub struct Panel {
    rename: Option<(u64, String)>,
    reset: Option<CacheReset>,
    pub message: String,
}

impl Drop for Panel {
    fn drop(&mut self) {
        if let Some(CacheReset::Running(worker)) = self.reset.take() {
            // Let an in-flight directory move or rollback finish on shutdown.
            let _ = worker.join();
        }
    }
}

pub enum Action {Select(PathBuf),Forget,Reset}
impl Panel {
    pub fn resetting(&self) -> bool {
        self.reset.is_some()
    }

    pub fn request_reset(&mut self, root: PathBuf, ctx: &egui::Context) {
        self.reset = Some(CacheReset::Waiting { root, requested: Instant::now() });
        self.message.clear();
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    /// Returns true once the reset finishes so the installation can be loaded again.
    pub fn poll_reset(&mut self, ctx: &egui::Context) -> bool {
        match self.reset.as_ref() {
            None => return false,
            Some(CacheReset::Waiting { root, requested }) => {
                if requested.elapsed() >= Duration::from_millis(150)
                    && mapper_studio::loading_progress::active().is_empty()
                {
                    let root = root.clone();
                    self.reset = Some(CacheReset::Running(std::thread::spawn(move || {
                        mapper_studio::installation::clear_verification_cache();
                        mapper_studio::client_cache::reset_in(&root)
                    })));
                }
            }
            Some(CacheReset::Running(worker)) if worker.is_finished() => {
                if let Some(CacheReset::Running(worker)) = self.reset.take() {
                    self.message = match worker.join() {
                        Ok(Ok(report)) if report.directories == 0 => "Asset cache is already empty.".into(),
                        Ok(Ok(report)) => format!("Archived {} asset cache groups.", report.directories),
                        Ok(Err(error)) => error,
                        Err(_) => "Asset cache reset worker stopped.".into(),
                    };
                    return true;
                }
            }
            Some(CacheReset::Running(_)) => {}
        }
        ctx.request_repaint_after(Duration::from_millis(100));
        false
    }

    pub fn controls(
        &mut self, ui: &mut egui::Ui, prefs: &mut mapper_studio::preferences::Preferences,
        current: Option<u64>, busy: bool,
    ) -> (bool, Option<Action>) {
        let mut changed = false;
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!self.resetting(), egui::Button::new("Add installation…")).clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .set_title("Add Rust client or dedicated-server folder").pick_folder()
            {
                match prefs.remember_installation(path, false) {
                    Ok(id) => {
                        let entry = prefs.installations.iter().find(|entry| entry.id == id).unwrap();
                        self.rename = Some((id, entry.name.clone()));
                        self.message.clear();
                        changed = true;
                        ui.memory_mut(|memory| memory.request_focus(egui::Id::new(("installation-name", id))));
                    }
                    Err(error) => self.message = error,
                }
            }
            if ui.add_enabled(!busy && !self.resetting(), egui::Button::new("Reset cache"))
                .on_hover_text("Rebuild shared extracted data. Maps, recipes and installation registrations are kept.")
                .clicked()
            {
                action = Some(Action::Reset);
            }
        });
        if prefs.installations.is_empty() {
            ui.label("Add a Rust client, Staging, or dedicated server folder.");
        }
        let entries = prefs.installations.clone();
        let mut remove = None;
        egui::ScrollArea::vertical().id_salt("rust-installations").max_height(260.).show(ui, |ui| {
            for entry in &entries {
                ui.push_id(entry.id, |ui| {
                    ui.add_space(4.);
                    if let Some((id, name)) = &mut self.rename && *id == entry.id {
                        let mut finish_rename = false;
                        ui.horizontal_wrapped(|ui| {
                            let id = egui::Id::new(("installation-name", entry.id));
                            let field = ui.add(egui::TextEdit::singleline(name).id(id)
                                .char_limit(80).desired_width(180.).hint_text("Installation name"));
                            let enter = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                            if ui.button("Save name").clicked() || enter {
                                match prefs.rename_installation(entry.id, name) {
                                    Ok(renamed) => {
                                        changed |= renamed;
                                        finish_rename = true;
                                        self.message.clear();
                                    }
                                    Err(error) => {
                                        self.message = error;
                                        field.request_focus();
                                    }
                                }
                            } else if ui.button("Cancel").clicked() || field.has_focus()
                                && ui.input(|input| input.key_pressed(egui::Key::Escape))
                            {
                                finish_rename = true;
                                self.message.clear();
                            }
                        });
                        if finish_rename {
                            self.rename = None;
                        }
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            ui.add(egui::Label::new(egui::RichText::new(&entry.name).strong()).truncate());
                            if current == Some(entry.id) {
                                ui.weak("In this recipe");
                            } else if ui.add_enabled(!busy, egui::Button::new("Use"))
                                .on_hover_text("Use this installation in the active recipe.").clicked()
                            {
                                action = Some(Action::Select(entry.path.clone()));
                            }
                            if ui.button("Rename").clicked() {
                                self.rename = Some((entry.id, entry.name.clone()));
                                self.message.clear();
                                ui.memory_mut(|memory| memory.request_focus(egui::Id::new(("installation-name", entry.id))));
                            }
                            if ui.add_enabled(!busy, egui::Button::new("Remove"))
                                .on_hover_text("Remove the registration from Mapper. Rust files stay on disk.").clicked()
                            {
                                remove = Some(entry.id);
                            }
                        });
                    }
                    let path = entry.path.display().to_string();
                    ui.add(egui::Label::new(egui::RichText::new(&path).small()).truncate())
                        .on_hover_text(&path);
                    ui.separator();
                });
            }
        });
        if let Some(id) = remove {
            prefs.forget_installation(id);
            if current == Some(id) {
                action = Some(Action::Forget);
            }
            changed = true;
        }
        if let Some(reset) = &self.reset {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.small(match reset {
                    CacheReset::Waiting { .. } => "Waiting for asset jobs…",
                    CacheReset::Running(_) => "Resetting asset cache…",
                });
            });
        }
        if !self.message.is_empty(){ui.small(&self.message);}
        (changed,action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_recipe_identity_restores_its_folder_after_using_another_installation() {
        use mapper_studio::{installation::{Installation, InstallationKind, SourceFile}, preferences::Preferences};
        let identity = |digest: &str| Installation {
            kind: InstallationKind::Client,
            native: SourceFile {
                relative_path: "RustClient_Data/Plugins/x86_64/RustNative.dll".into(),
                sha256: digest.repeat(64),
                bytes: 1,
            },
            scene_manifest: None,
        };
        let regular = identity("a");
        let staging = identity("b");
        let mut prefs = Preferences::default();
        let regular_id = prefs.remember_installation("C:/Steam/Rust".into(), true).unwrap();
        prefs.remember_installation("D:/Steam/Rust Staging".into(), true).unwrap();
        prefs.installations[0].identity = Some(regular.clone());
        prefs.installations[1].identity = Some(staging.clone());
        assert!(prefs.rename_installation(regular_id, "  Live  ").unwrap());
        assert!(prefs.rename_installation(regular_id, " ").is_err());

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        prefs.save(&path).unwrap();
        let mut prefs = Preferences::load(&path).unwrap();
        assert_eq!(prefs.installation_for_source(&regular).unwrap().name, "Live");
        assert_eq!(prefs.restore_installation(Some(&regular)), Some("C:/Steam/Rust".into()));
        assert_eq!(prefs.restore_installation(Some(&staging)), Some("D:/Steam/Rust Staging".into()));
        assert_eq!(prefs.restore_installation(None), Some("D:/Steam/Rust Staging".into()));
        prefs.forget_installation(regular_id);
        assert_eq!(prefs.restore_installation(Some(&regular)), None);
    }

    #[test]
    fn installation_restore_waits_for_cache_archive_to_finish() {
        let ctx = egui::Context::default();
        let directory = tempfile::tempdir().unwrap();
        let cache = directory.path().join("papyrus-prefab-cache");
        std::fs::create_dir(&cache).unwrap();
        let root = directory.path().to_owned();
        let rust = root.join("rust");
        let mut app = crate::tests::fixture(&ctx);
        app.restore_source = true;
        app.preferences.rust_folder = Some(rust.clone());
        let (release, wait) = std::sync::mpsc::channel();
        app.installation_library.reset = Some(CacheReset::Running(std::thread::spawn(move || {
            wait.recv().map_err(|error| error.to_string())?;
            mapper_studio::client_cache::reset_in(&root)
        })));

        app.tick_preferences(&ctx);
        assert!(app.installation_library.resetting());
        assert!(app.restore_source && !app.source.inspecting());
        assert!(cache.is_dir());
        release.send(()).unwrap();

        let deadline = Instant::now() + Duration::from_secs(5);
        while app.installation_library.resetting() && Instant::now() < deadline {
            app.tick_preferences(&ctx);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!app.installation_library.resetting());
        assert!(!app.restore_source && app.source.inspecting());
        assert_eq!(app.source.selected_root().as_deref(), Some(rust.as_path()));
        assert!(!cache.exists());
        assert!(app.installation_library.message.contains("Archived 1 asset cache"));
    }
}
