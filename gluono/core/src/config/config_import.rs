//! An import: what an export adds to a machine, what it replaces and what
//! it skips, and the change of the machine's two files it makes.

use crate::config::{ConfigExport, MachineConfig, Site, Storage};

/// What an import adds, replaces and skips. A site is matched by its host
/// and a storage by its name, each list in the export's order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigImport {
    /// The sites of hosts the machine lacks.
    pub added_sites: Vec<Site>,
    /// The sites of hosts the machine has, replaced under `--replace`.
    pub replaced_sites: Vec<Site>,
    /// The sites of hosts the machine has, left as they are.
    pub skipped_sites: Vec<Site>,
    /// The storages of names the machine lacks.
    pub added_storages: Vec<Storage>,
    /// The storages of names the machine has, replaced under `--replace`.
    pub replaced_storages: Vec<Storage>,
    /// The storages of names the machine has, left as they are.
    pub skipped_storages: Vec<Storage>,
    /// How many sites and storages of the export are of a kind this Gluono
    /// does not know. They are skipped.
    pub unknown_kind_count: usize,
}

impl ConfigImport {
    /// Returns what an export adds to a machine, replaces and skips.
    ///
    /// # Arguments
    ///
    /// * `is_replace` - Whether a site or a storage the machine has already
    ///   is replaced by the export's.
    pub fn plan(machine: &MachineConfig, export: &ConfigExport, is_replace: bool) -> Self {
        let mut plan = Self {
            unknown_kind_count: export.unknown_sites.len(),
            ..Self::default()
        };
        for site in &export.sites {
            let is_known = machine
                .document
                .sites
                .iter()
                .any(|known| known.host == site.host);
            let list = match (is_known, is_replace) {
                (false, _) => &mut plan.added_sites,
                (true, true) => &mut plan.replaced_sites,
                (true, false) => &mut plan.skipped_sites,
            };
            list.push(site.clone());
        }
        for storage in &export.storages {
            if storage
                .unknown_kind(export.storage_key(&storage.name))
                .is_some()
            {
                plan.unknown_kind_count += 1;
                continue;
            }
            let is_known = machine.document.storage(&storage.name).is_some();
            let list = match (is_known, is_replace) {
                (false, _) => &mut plan.added_storages,
                (true, true) => &mut plan.replaced_storages,
                (true, false) => &mut plan.skipped_storages,
            };
            list.push(storage.clone());
        }
        plan
    }

    /// Returns whether the import changes nothing.
    pub fn is_unchanged(&self) -> bool {
        self.added_sites.is_empty()
            && self.replaced_sites.is_empty()
            && self.added_storages.is_empty()
            && self.replaced_storages.is_empty()
    }

    /// Returns the storages the import writes: the added, then the replaced.
    pub fn written_storages(&self) -> impl Iterator<Item = &Storage> {
        self.added_storages.iter().chain(&self.replaced_storages)
    }

    /// Writes the added and replaced sites and storages of an export into a
    /// machine's document and secrets, with their tokens and keys. A site
    /// or a storage replaced takes the export's token or key, or none.
    pub fn apply(&self, machine: &mut MachineConfig, export: &ConfigExport) {
        let document = &mut machine.document;
        let secrets = &mut machine.secrets;
        for site in self.added_sites.iter().chain(&self.replaced_sites) {
            secrets.sites.retain(|token| token.host != site.host);
            secrets.sites.extend(export.site_token(site).cloned());
            match document
                .sites
                .iter_mut()
                .find(|known| known.host == site.host)
            {
                Some(known) => *known = site.clone(),
                None => document.sites.push(site.clone()),
            }
        }
        for storage in self.written_storages() {
            secrets.storages.retain(|key| key.name() != storage.name);
            secrets
                .storages
                .extend(export.storage_key(&storage.name).cloned());
            match document
                .storages
                .iter_mut()
                .find(|known| known.name == storage.name)
            {
                Some(known) => *known = storage.clone(),
                None => document.storages.push(storage.clone()),
            }
        }
    }
}

#[cfg(test)]
// A test fails by panicking.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    use crate::config::UnknownFields;
    use crate::config::{
        ConfigDocument, DirectoryAddress, Secret, SecretsDocument, SiteKind, SiteToken,
        StorageAddress,
    };

    fn site(account: &str) -> Site {
        Site {
            kind: SiteKind::Github,
            host: "github.com".to_owned(),
            account: account.to_owned(),
            scopes: None,
            is_used_by_git: true,
            unknown_fields: UnknownFields::default(),
        }
    }

    fn storage(name: &str, path: &str) -> Storage {
        Storage {
            name: name.to_owned(),
            address: StorageAddress::Directory(DirectoryAddress {
                path: PathBuf::from(path),
                unknown_fields: UnknownFields::default(),
            }),
            unknown_fields: UnknownFields::default(),
        }
    }

    fn token(account: &str, value: &str) -> SiteToken {
        SiteToken {
            host: "github.com".to_owned(),
            account: account.to_owned(),
            token: Secret::new(value.to_owned()),
            refresh_token: None,
            expires_at: None,
            unknown_fields: UnknownFields::default(),
        }
    }

    fn machine(sites: Vec<Site>, storages: Vec<Storage>, tokens: Vec<SiteToken>) -> MachineConfig {
        let mut secrets = SecretsDocument::for_new_machine().unwrap();
        secrets.sites = tokens;
        MachineConfig {
            document: ConfigDocument {
                sites,
                storages,
                ..ConfigDocument::default()
            },
            secrets,
        }
    }

    #[test]
    fn a_site_git_does_not_use_moves_with_its_switch_off() {
        let off = Site {
            is_used_by_git: false,
            ..site("first")
        };
        let source = machine(
            vec![off.clone()],
            Vec::new(),
            vec![token("first", "token-one")],
        );
        let export = ConfigExport::of_machine(&source);
        let json = serde_json::to_string(&export.sites).unwrap();
        assert!(json.contains("\"is_used_by_git\":false"), "{json}");
        let mut target = machine(Vec::new(), Vec::new(), Vec::new());
        ConfigImport::plan(&target, &export, false).apply(&mut target, &export);
        assert_eq!(target.document.sites, vec![off]);
    }

    #[test]
    fn an_import_into_a_new_machine_adds_everything() {
        let source = machine(
            vec![site("first")],
            vec![storage("lab-nas", "/srv/nas")],
            vec![token("first", "token-one")],
        );
        let export = ConfigExport::of_machine(&source);
        let mut target = machine(Vec::new(), Vec::new(), Vec::new());
        let key = target.secrets.machine_key.clone();
        let plan = ConfigImport::plan(&target, &export, false);
        assert_eq!(plan.added_sites, source.document.sites);
        assert_eq!(plan.added_storages, source.document.storages);
        assert!(!plan.is_unchanged());
        plan.apply(&mut target, &export);
        assert_eq!(target.document.sites, source.document.sites);
        assert_eq!(target.document.storages, source.document.storages);
        assert_eq!(target.secrets.sites, source.secrets.sites);
        assert_eq!(target.secrets.machine_key, key);
    }

    #[test]
    fn names_the_machine_has_are_skipped_unless_replaced() {
        let source = machine(
            vec![site("second")],
            vec![
                storage("lab-nas", "/srv/new"),
                storage("other", "/srv/other"),
            ],
            vec![token("second", "token-two")],
        );
        let export = ConfigExport::of_machine(&source);
        let before = machine(
            vec![site("first")],
            vec![storage("lab-nas", "/srv/old")],
            vec![token("first", "token-one")],
        );
        let plan = ConfigImport::plan(&before, &export, false);
        assert_eq!(plan.skipped_sites, vec![site("second")]);
        assert_eq!(plan.skipped_storages, vec![storage("lab-nas", "/srv/new")]);
        assert_eq!(plan.added_storages, vec![storage("other", "/srv/other")]);
        let mut kept = before.clone();
        plan.apply(&mut kept, &export);
        assert_eq!(kept.document.sites, before.document.sites);
        assert_eq!(kept.secrets.sites, before.secrets.sites);
        assert_eq!(
            kept.document.storages,
            vec![
                storage("lab-nas", "/srv/old"),
                storage("other", "/srv/other")
            ]
        );

        let plan = ConfigImport::plan(&before, &export, true);
        assert_eq!(plan.replaced_sites, vec![site("second")]);
        assert_eq!(plan.replaced_storages, vec![storage("lab-nas", "/srv/new")]);
        let mut replaced = before.clone();
        plan.apply(&mut replaced, &export);
        assert_eq!(replaced.document.sites, vec![site("second")]);
        assert_eq!(replaced.secrets.sites, vec![token("second", "token-two")]);
        assert_eq!(
            replaced.document.storages,
            vec![
                storage("lab-nas", "/srv/new"),
                storage("other", "/srv/other")
            ]
        );
    }

    #[test]
    fn an_import_skips_and_counts_the_entries_of_an_unknown_kind() {
        let export: ConfigExport = serde_json::from_str(
            r#"{"format": "gluono-export", "gluono": "0.9.0",
                "sites": [{"kind": "gitlab", "host": "gitlab.com", "account": "b"},
                          {"kind": "github", "host": "github.com", "account": "a",
                           "avatar": "x.png"}],
                "storages": [
                  {"name": "drive", "address": {"kind": "google_drive", "folder": "f"}},
                  {"name": "lab-nas", "address": {"kind": "directory", "path": "/srv"}},
                  {"name": "r2-main", "address": {"kind": "s3", "provider": "r2",
                   "endpoint": "https://e", "bucket": "b", "region": "auto",
                   "is_path_style": true}}],
                "site_tokens": [],
                "storage_keys": [
                  {"kind": "s3_session", "name": "r2-main", "session": "s"}]}"#,
        )
        .unwrap();
        let mut target = machine(Vec::new(), Vec::new(), Vec::new());
        let plan = ConfigImport::plan(&target, &export, false);
        assert_eq!(plan.unknown_kind_count, 3);
        assert_eq!(plan.added_sites.len(), 1);
        assert_eq!(
            plan.added_storages
                .iter()
                .map(|storage| storage.name.as_str())
                .collect::<Vec<_>>(),
            ["lab-nas"]
        );
        plan.apply(&mut target, &export);
        assert_eq!(
            target.document.sites[0].unknown_fields.text("avatar"),
            Some("x.png")
        );
        assert!(target.document.unknown_sites.is_empty());
        assert!(target.secrets.storages.is_empty());
    }

    #[test]
    fn an_import_of_what_the_machine_has_changes_nothing() {
        let source = machine(
            vec![site("first")],
            vec![storage("lab-nas", "/srv/nas")],
            vec![],
        );
        let export = ConfigExport::of_machine(&source);
        let plan = ConfigImport::plan(&source, &export, false);
        assert!(plan.is_unchanged());
        let mut target = source.clone();
        plan.apply(&mut target, &export);
        assert_eq!(target, source);
    }
}
