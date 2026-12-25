//! Extension preferences and aggregate outcomes. No credentials or local paths are exported.
use crate::{
    app::{App, Msg},
    extensions,
    store::{self, Installed},
};
use crate::compat::{FileDialogOptions, Tx};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stats {
    pub passed: u64,
    pub failed: u64,
    pub speed_sum: u64,
    pub transfers: u64,
}

impl Stats {
    pub fn summary(&self) -> String {
        let total = self.passed.saturating_add(self.failed);
        if total == 0 {
            return "No Completed Attempts Yet".into();
        }
        let mut text = format!(
            "{} of {total} Successful ({:.0}%)",
            self.passed,
            100. * self.passed as f64 / total as f64
        );
        if self.transfers > 0 {
            text.push_str(&format!(
                " · {:.2} MiB/s Average",
                self.speed_sum as f64 / self.transfers as f64 / 1048576.
            ));
        }
        text
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backup {
    version: u32,
    preferred: BTreeMap<String, String>,
    options: BTreeMap<String, String>,
    disabled: BTreeSet<String>,
    lyrics: crate::lyrics::Preferences,
}

impl Backup {
    /// For the scene that asks before restoring.
    pub fn empty() -> Box<Backup> {
        Box::new(Backup { version: 1, preferred: BTreeMap::new(), options: BTreeMap::new(), disabled: BTreeSet::new(), lyrics: Default::default() })
    }
}

fn read_backup(path: &Path) -> Result<Backup, String> {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    if file.metadata().map_err(|e| e.to_string())?.len() > 1024 * 1024 {
        return Err("Configuration exceeds 1 MiB.".into());
    }
    let value: Backup =
        serde_json::from_reader(file).map_err(|_| "Invalid Flacora extension configuration.")?;
    if value.version != 1 {
        return Err("Unsupported configuration version.".into());
    }
    for id in value
        .disabled
        .iter()
        .chain(value.preferred.values())
        .chain(value.lyrics.provider.iter())
    {
        extensions::valid_id(id)?;
    }
    for (key, option) in &value.options {
        let (id, name) = key.split_once('/').ok_or("Invalid option key.")?;
        extensions::valid_id(id)?;
        if name.is_empty() || option.contains('\0') {
            return Err("Invalid extension option.".into());
        }
    }
    Ok(value)
}

impl App {
    pub fn enabled_extensions(&self) -> impl Iterator<Item = &Installed> {
        self.installed
            .iter()
            .filter(|e| !self.settings.disabled.contains(&e.manifest.id))
    }

    pub fn log_attempt(&mut self, id: String, passed: bool, speed: Option<u64>) {
        let stats = self.settings.stats.entry(id).or_default();
        if passed {
            stats.passed = stats.passed.saturating_add(1);
            if let Some(rate) = speed.filter(|v| *v > 0) {
                stats.speed_sum = stats.speed_sum.saturating_add(rate);
                stats.transfers = stats.transfers.saturating_add(1);
            }
        } else {
            stats.failed = stats.failed.saturating_add(1);
        }
        self.save_settings();
    }

    pub fn toggle_extension(&mut self, id: &str) {
        if self.running_extension(id) || self.removing.contains(id) {
            self.warn("Wait for this extension to finish.");
            return;
        }
        if !self.settings.disabled.remove(id) {
            self.settings.disabled.insert(id.into());
            self.catalog.clear_for_removed(id);
        } else {
            self.check_extension(id);
        }
        self.refresh_choices();
        self.save_settings();
    }

    fn refresh_choices(&mut self) {
        for index in 0..self.jobs.len() {
            if self.jobs[index].status == crate::jobs::Status::Choosing {
                self.jobs[index].choices = self.download_choices(&self.jobs[index].links);
            }
        }
    }

    pub fn export_extensions(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions {
            title: "Back Up Extension Settings".into(),
            file_name: Some("flacora-extensions.json".into()),
            ..Default::default()
        }
        .filter("JSON", &["json"]);
        tx.save_file(options, |s: &mut App, result, _| match result {
            Ok(Some(path)) => {
                let settings = &s.settings;
                let backup = Backup {
                    version: 1,
                    preferred: settings.preferred.clone(),
                    options: settings.options.clone(),
                    disabled: settings.disabled.clone(),
                    lyrics: settings.lyrics.clone(),
                };
                let work = move || {
                    Msg::ExtensionBackup(
                        serde_json::to_vec_pretty(&backup)
                            .map_err(|e| e.to_string())
                            .and_then(|data| store::write_atomic(&path, &data)),
                    )
                };
                if s.link.is_some() {
                    s.background(work)
                } else {
                    s.apply(work())
                }
            }
            Err(e) => s.error(e.to_string()),
            _ => {}
        });
    }

    pub fn import_extensions(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions {
            title: "Restore Extension Settings".into(),
            ..Default::default()
        }
        .filter("JSON", &["json"]);
        tx.open_file(options, |s: &mut App, result, _| match result {
            Ok(Some(path)) => {
                let work = move || Msg::ReadBackup(read_backup(&path).map(Box::new));
                if s.link.is_some() {
                    s.background(work)
                } else {
                    s.apply(work())
                }
            }
            Err(e) => s.error(e.to_string()),
            _ => {}
        });
    }

    pub fn apply_backup(&mut self) {
        let Some(backup) = self.restore_extensions.take() else {
            return;
        };
        if self.active_jobs() > 0 || self.catalog.busy() || self.importing > 0 {
            self.warn("Finish active jobs before restoring extension settings.");
            return;
        }
        let Backup {
            preferred,
            options,
            disabled,
            lyrics,
            ..
        } = *backup;
        self.settings.preferred = preferred;
        self.settings.options = options;
        self.settings.disabled = disabled;
        self.settings.lyrics = lyrics;
        for id in &self.settings.disabled {
            self.catalog.clear_for_removed(id);
        }
        for item in self.installed.clone() {
            self.migrate_extension_references(&item);
        }
        self.refresh_choices();
        self.save_settings();
        self.success("Extension settings restored.");
    }

    pub fn verify_install(&mut self, id: &str) {
        let Some(item) = self.installed.iter().find(|i| i.manifest.id == id).cloned() else {
            return;
        };
        let work = move || {
            Msg::Checksum(
                store::verify_binaries(&item.dir, &item.manifest).map(|_| item.manifest.name),
            )
        };
        if self.link.is_some() {
            self.background(work)
        } else {
            self.apply(work())
        }
    }
}
