use super::*;
use std::io::Write;

#[test]
fn status_checks_distinguish_outages_from_inconclusive_responses() {
    assert_eq!(http_status(StatusCode::OK), ExtensionStatus::Online);
    assert!(matches!(http_status(StatusCode::SERVICE_UNAVAILABLE), ExtensionStatus::Offline(_)));
    for status in [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN, StatusCode::TOO_MANY_REQUESTS] {
        assert!(matches!(http_status(status), ExtensionStatus::Unknown(_)));
    }
    assert_eq!(reported_health(&StatusResponse::Health, &serde_json::json!({"status": "degraded"})), Some(ExtensionStatus::Degraded));
    assert!(matches!(reported_health(&StatusResponse::Health, &serde_json::json!({"status": "unhealthy"})), Some(ExtensionStatus::Offline(_))));
}

#[test]
fn status_response_checks_the_declared_array_field() {
    let profile = StatusResponse::NonemptyArray { field: "items".into() };
    assert_eq!(reported_health(&profile, &serde_json::json!({"items":[{"id":"recording-id"}]})), Some(ExtensionStatus::Online));
    assert_eq!(reported_health(&profile, &serde_json::json!({"items":[]})), None);
}

#[test]
fn rate_limited_probes_respect_the_api_interval_and_retry_after() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let date = httpdate::fmt_http_date(now + Duration::from_secs(5));
    assert_eq!(probe_retry_delay(Some(&date), now), Some(Duration::from_secs(5)));
    assert_eq!(probe_retry_delay(Some("0"), now), Some(PROBE_INTERVAL));
    assert_eq!(probe_retry_delay(Some("15"), now), None);
    assert_eq!(probe_retry_delay(None, now), Some(Duration::from_secs(3)));
}

#[test]
fn download_layout_and_automatic_tagging_default_for_old_settings_and_persist() {
    let (_guard, paths) = temp_root("layout");
    fs::write(paths.settings(), r#"{"output":"test-downloads"}"#).unwrap();
    let mut settings = load_settings(&paths);
    assert_eq!(settings.layout, crate::output::Layout::default());
    assert!(!settings.auto_tag);
    assert_eq!(settings.lyrics, crate::lyrics::Preferences::default());
    assert_eq!(settings.finishing, crate::finishing::Preferences::default());
    settings.layout = crate::output::Layout {
        filename: crate::output::Filename::NumberedArtistTitle,
        folders: crate::output::Folders::TrackArtistAlbum,
        disc_folders: true,
        ..Default::default()
    };
    settings.finishing = crate::finishing::Preferences { gain: crate::finishing::Gain::Album, cover_file: true, cover_side: Some(800) };
    settings.auto_tag = true;
    settings.lyrics.provider = Some("lrclib".into());
    settings.lyrics.embed = true;
    save_settings(&paths, &settings).unwrap();
    assert_eq!(load_settings(&paths), settings);
}

#[test]
fn verifier_settings_persist_and_values_that_cannot_be_chosen_get_defaults() {
    use crate::flac_checker::{Analysis, Look, Palette, Preferences, WindowFunction};
    let (_guard, paths) = temp_root("verifier");
    let mut settings = Settings {
        verifier: Preferences {
            analysis: Analysis { channel: Some(1), window: 8192, function: WindowFunction::BlackmanHarris },
            look: Look { low: -100, high: -20, palette: Palette::Heat },
        },
        ..Default::default()
    };
    save_settings(&paths, &settings).unwrap();
    assert_eq!(load_settings(&paths), settings);
    // A bad part leaves the other one alone.
    let text = fs::read_to_string(paths.settings()).unwrap();
    fs::write(paths.settings(), text.replace("8192", "7")).unwrap();
    settings.verifier.analysis = Analysis::default();
    assert_eq!(load_settings(&paths), settings);
    fs::write(paths.settings(), r#"{"verifier":{"analysis":{"window":4096},"look":{"low":0,"high":0}}}"#).unwrap();
    assert_eq!(load_settings(&paths).verifier, Preferences::default());
}

#[test]
fn theme_presets_persist_independently_of_existing_color_modes() {
    let (_guard, paths) = temp_root("theme");
    for json in [r#"{"theme":"dark"}"#, r#"{"theme":"dark","theme_preset":"unknown"}"#] {
        fs::write(paths.settings(), json).unwrap();
        let settings = load_settings(&paths);
        assert_eq!(settings.theme, Theme::Dark);
        assert_eq!(settings.theme_preset, ThemePreset::Neutral);
    }
    let mut settings = load_settings(&paths);
    for preset in ThemePreset::ALL {
        settings.theme_preset = preset;
        save_settings(&paths, &settings).unwrap();
        assert_eq!(load_settings(&paths), settings);
    }
}

/// A fresh Flacora data folder that cleans itself up on drop.
fn temp_root(name: &str) -> (tempfile::TempDir, Paths) {
    let dir = tempfile::Builder::new().prefix(&format!("flacora-test-{name}-")).tempdir().unwrap();
    let paths = Paths { root: dir.path().to_path_buf() };
    (dir, paths)
}

/// Writes a package with the given manifest version and, optionally, the executable.
fn package(dir: &Path, version: &str, with_exe: bool) -> PathBuf {
    let mut manifest = crate::fixtures::manifest_json("nereus").clone();
    manifest["version"] = version.into();
    package_with_manifest(dir, &format!("nereus-{version}"), &manifest.to_string(), with_exe)
}

fn package_with_manifest(dir: &Path, name: &str, manifest: &str, with_exe: bool) -> PathBuf {
    let exe = crate::extensions::parse_manifest(manifest).unwrap().executable[crate::extensions::platform()].clone();
    let path = dir.join(format!("{name}.{PACKAGE}"));
    let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("extension.json", options).unwrap();
    zip.write_all(manifest.as_bytes()).unwrap();
    if with_exe {
        zip.start_file(exe.as_str(), options).unwrap();
        zip.write_all(b"not really a program").unwrap();
    }
    zip.finish().unwrap();
    path
}

#[test]
fn executable_checksums_are_checked_before_replacing_an_install(){
    let (_guard,paths)=temp_root("checksums");
    let mut manifest=crate::fixtures::manifest_json("nereus").clone();
    let exe=manifest["executable"][crate::extensions::platform()].as_str().unwrap().to_owned();
    use sha2::Digest;
    manifest["sha256"][&exe]=format!("{:x}",sha2::Sha256::digest(b"not really a program")).into();
    let package=package_with_manifest(&paths.root,"ok",&manifest.to_string(),true);
    let installed=install_file(&paths,&package,|_|true).unwrap();
    verify_binaries(&installed.dir,&installed.manifest).unwrap();
    manifest["sha256"][&exe]="0".repeat(64).into();
    let bad=package_with_manifest(&paths.root,"bad",&manifest.to_string(),true);
    assert!(install_file(&paths,&bad,|_|true).unwrap_err().contains("mismatch"));
    verify_binaries(&installed.dir,&installed.manifest).unwrap();
    std::fs::write(installed.executable().unwrap(),b"modified").unwrap();
    assert!(verify_binaries(&installed.dir,&installed.manifest).is_err());
}

#[test]
fn installing_an_updated_package_replaces_the_disabled_package_and_keeps_user_data() {
    let (_guard, paths) = temp_root("package-format");
    let mut old = crate::fixtures::manifest_json("apollo").clone();
    let stable_id = "original-source";
    old["id"] = stable_id.into();
    old["name"] = "Original Downloader".into();
    old.as_object_mut().unwrap().remove("package_format");
    let old_package = package_with_manifest(&paths.root, "old", &old.to_string(), true);
    assert_eq!(install_file(&paths, &old_package, |_| true).unwrap_err(), extensions::PACKAGE_UPDATE_REQUIRED);

    old["package_format"] = 2.into();
    let old_package = package_with_manifest(&paths.root, "previous-format", &old.to_string(), true);
    assert_eq!(install_file(&paths, &old_package, |_| true).unwrap_err(), extensions::PACKAGE_UPDATE_REQUIRED);
    let dir = paths.extension(stable_id);
    fs::create_dir_all(&dir).unwrap();
    unpack(&old_package, &dir).unwrap();
    let installed = load_installed(&paths).remove(0);
    assert!(installed.manifest.requires_update() && installed.executable().is_none());
    assert_eq!(check_status(&paths, &HelperPaths::default(), &installed, &runner::JobHandle::detached()),
        ExtensionStatus::Unknown(extensions::PACKAGE_UPDATE_REQUIRED.into()));

    let data = paths.data(stable_id);
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("preferences"), b"keep").unwrap();
    let mut settings = Settings::default();
    settings.preferred.insert("tidal".into(), stable_id.into());
    save_settings(&paths, &settings).unwrap();

    let mut updated = crate::fixtures::manifest_json("apollo").clone();
    updated["id"] = stable_id.into();
    updated["version"] = "1.0.99".into();
    let package = package_with_manifest(&paths.root, "updated", &updated.to_string(), true);
    let replacement = install_file(&paths, &package, |_| true).unwrap();
    assert_eq!(replacement.dir, dir);
    let installed = load_installed(&paths);
    assert_eq!(installed.len(), 1);
    assert_eq!(installed[0].manifest.name, "Apollo");
    assert_eq!(installed[0].manifest.version, "1.0.99");
    assert!(replacement.executable().unwrap().is_file());
    assert_eq!(fs::read(data.join("preferences")).unwrap(), b"keep");
    assert_eq!(load_settings(&paths), settings);
}

#[test]
fn web_package_replaces_its_legacy_metadata_install_only_when_idle() {
    let (_guard, paths) = temp_root("web-rename");
    let web = crate::fixtures::manifest_json("spotify-web").to_string();
    let legacy = web.replace("spotify-web", "spotify-metadata");
    let old_package = package_with_manifest(&paths.root, "old-spotify", &legacy, true);
    install_file(&paths, &old_package, |_| true).unwrap();
    let saved_data = paths.data("spotify-metadata");
    fs::create_dir_all(&saved_data).unwrap();
    fs::write(saved_data.join("marker"), b"keep").unwrap();

    let new_package = package_with_manifest(&paths.root, "new-spotify", &web, true);
    assert!(install_file(&paths, &new_package, |id| id != "spotify-metadata").unwrap_err().contains("in use"));
    let broken = package_with_manifest(&paths.root, "broken-spotify", &web, false);
    assert!(install_file(&paths, &broken, |_| true).unwrap_err().contains("missing its executable"));
    assert_eq!(load_installed(&paths)[0].manifest.id, "spotify-metadata");
    install_file(&paths, &new_package, |_| true).unwrap();
    let installed = load_installed(&paths);
    assert_eq!(installed.len(), 1);
    assert_eq!(installed[0].manifest.id, "spotify-web");
    assert!(saved_data.join("marker").is_file());
    assert_eq!(fs::read_dir(paths.extensions()).unwrap().count(), 1, "superseded backup cleaned up");
    assert!(install_file(&paths, &old_package, |_| true).unwrap_err().contains("spotify-web"));
}

#[test]
fn universal_packages_install_and_select_the_current_platform_executable() {
    let (_guard, paths) = temp_root("universal");
    let platforms = ["windows-x64", "linux-x64", "linux-arm64", "macos-x64", "macos-arm64"];
    let mut manifest = crate::fixtures::manifest_json("nereus").clone();
    let executables: serde_json::Map<String, serde_json::Value> = platforms.iter().map(|platform| {
        let name = if *platform == "windows-x64" { "nereus.exe" } else { "nereus" };
        ((*platform).to_owned(), format!("bin/{platform}/{name}").into())
    }).collect();
    manifest["executable"] = executables.clone().into();
    let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    archive.start_file("extension.json", zip::write::SimpleFileOptions::default()).unwrap();
    archive.write_all(manifest.to_string().as_bytes()).unwrap();
    for platform in platforms {
        archive.start_file(executables[platform].as_str().unwrap(), zip::write::SimpleFileOptions::default().unix_permissions(0o755)).unwrap();
        archive.write_all(platform.as_bytes()).unwrap();
    }
    let mut payload = archive.finish().unwrap().into_inner();
    let nonce = [0; 12];
    Aes256Gcm::new(FEXT_KEY.into()).encrypt_in_place(&Nonce::from(nonce), FEXT_HEADER, &mut payload).unwrap();
    let mut envelope = FEXT_HEADER.to_vec();
    envelope.extend_from_slice(&nonce);
    envelope.extend_from_slice(&payload);
    let package = paths.root.join("nereus-1.0.1.fext");
    fs::write(&package, envelope).unwrap();
    let installed = install_file(&paths, &package, |_| true).unwrap();
    let platform = crate::extensions::platform();
    assert_eq!(fs::read(installed.executable().unwrap()).unwrap(), platform.as_bytes());
    for relative in installed.manifest.executable.values() {
        assert!(installed.dir.join(relative).is_file());
    }
    let reloaded = load_installed(&paths);
    assert_eq!(reloaded[0].executable(), installed.executable());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_ne!(fs::metadata(installed.executable().unwrap()).unwrap().permissions().mode() & 0o111, 0);
    }
}

#[test]
fn a_package_file_installs_and_a_newer_one_replaces_it() {
    let (_guard, paths) = temp_root("install");
    let first = install_file(&paths, &package(&paths.root, "0.1.0", true), |_| true).unwrap();
    assert_eq!(first.manifest.id, "nereus");
    assert!(first.executable().unwrap().is_file());

    let update = package(&paths.root, "0.2.0", true);
    let nonce = [0; 12];
    let mut payload = fs::read(&update).unwrap();
    Aes256Gcm::new(FEXT_KEY.into())
        .encrypt_in_place(&Nonce::from(nonce), FEXT_HEADER, &mut payload)
        .unwrap();
    let mut envelope = FEXT_HEADER.to_vec();
    envelope.extend_from_slice(&nonce);
    envelope.extend_from_slice(&payload);
    fs::write(&update, &envelope).unwrap();
    install_file(&paths, &update, |_| true).unwrap();
    let installed = load_installed(&paths);
    assert_eq!(installed.len(), 1, "staging folders are not read as extensions");
    assert_eq!(installed[0].manifest.version, "0.2.0");

    let last = envelope.last_mut().unwrap();
    *last ^= 1;
    fs::write(&update, envelope).unwrap();
    let error = install_file(&paths, &update, |_| true).unwrap_err();
    assert!(error.contains("Could not decrypt this package"), "{error}");
    assert_eq!(load_installed(&paths)[0].manifest.version, "0.2.0");
    assert_eq!(fs::read_dir(paths.extensions()).unwrap().count(), 1);
}

#[test]
fn web_packages_below_the_tag_writer_minimum_are_refused() {
    let (_guard, paths) = temp_root("tag-writer-version");
    let mut manifest = crate::fixtures::manifest_json("tidal-web").clone();
    for version in ["1.0.0", "1.0.1-rc.1"] {
        manifest["version"] = version.into();
        manifest["writes_tags"] = false.into();
        let old = package_with_manifest(&paths.root, version, &manifest.to_string(), true);
        assert!(install_file(&paths, &old, |_| true).unwrap_err().contains("v1.0.1"));
        assert!(load_installed(&paths).is_empty());
    }
    manifest["version"] = "1.0.1".into();
    manifest["writes_tags"] = true.into();
    let current = package_with_manifest(&paths.root, "1.0.1", &manifest.to_string(), true);
    let installed = install_file(&paths, &current, |_| true).unwrap();
    assert!(installed.manifest.can_write_tags());
}

#[test]
fn installed_browser_ignores_staging_and_incomplete_folders() {
    let (_guard, paths) = temp_root("browser");
    let staging = paths.browser().join("chromium-123.4.tmp").join(CLOAKBROWSER_EXECUTABLE);
    fs::create_dir_all(staging.parent().unwrap()).unwrap();
    fs::write(&staging, b"test browser").unwrap();
    let installed = paths.browser().join("chromium-123.4");
    fs::create_dir_all(&installed).unwrap();
    assert_eq!(installed_browser(&paths.browser()), None);

    let executable = installed.join(CLOAKBROWSER_EXECUTABLE);
    fs::create_dir_all(executable.parent().unwrap()).unwrap();
    fs::write(executable, b"test browser").unwrap();
    assert_eq!(installed_browser(&paths.browser()), Some("123.4".into()));
}

#[test]
fn ffmpeg_reports_its_version_without_build_labels_or_copyright() {
    assert_eq!(ffmpeg_version("ffmpeg version 7.1.1 Copyright (c) the FFmpeg developers"), Some("7.1.1"));
    assert_eq!(ffmpeg_version("ffmpeg version 9.0-essentials_build-www.gyan.dev\nconfiguration: ..."), Some("9.0"));
    assert_eq!(ffmpeg_version("ffmpeg version N-118123-gabc123 Copyright (c)"), Some("N-118123-gabc123"));
}

#[test]
fn custom_helpers_are_passed_to_extensions_that_request_them() {
    let (_guard, paths) = temp_root("helper-env");
    let helpers = HelperPaths {
        ffmpeg_dir: Some(paths.root.join("FFmpeg Tools")),
        browser_executable: Some(paths.browser().join(CLOAKBROWSER_EXECUTABLE)),
    };
    let browser = paths.browser();
    let fill = extensions::Fill { url: "", file: "", output: "", data: "", browser: &browser.to_string_lossy() };
    let env = helpers.command_env(&paths, &crate::fixtures::manifest("nereus"), &fill);
    let (_, path) = env.iter().find(|(name, _)| name == "PATH").unwrap();
    assert_eq!(std::env::split_paths(path).next(), helpers.ffmpeg_dir);
    assert!(env.iter().any(|(name, value)| name == "FLACORA_HOME" && *value == paths.root.to_string_lossy()));
    assert!(!env.iter().any(|(name, _)| name == "CLOAKBROWSER_EXECUTABLE"));

    let env = helpers.command_env(&paths, &crate::fixtures::manifest("zeus"), &fill);
    assert!(env.iter().any(|(name, value)| name == "CLOAKBROWSER_EXECUTABLE"
        && *value == helpers.browser_executable.as_ref().unwrap().to_string_lossy()));
    assert!(!env.iter().any(|(name, _)| name == "PATH"));
}

#[test]
fn a_package_without_its_executable_leaves_the_installed_one_alone() {
    let (_guard, paths) = temp_root("broken");
    install_file(&paths, &package(&paths.root, "0.1.0", true), |_| true).unwrap();
    let error = install_file(&paths, &package(&paths.root, "0.2.0", false), |_| true).unwrap_err();
    assert!(error.contains("missing its executable"), "{error}");
    assert_eq!(load_installed(&paths)[0].manifest.version, "0.1.0");
    assert_eq!(fs::read_dir(paths.extensions()).unwrap().count(), 1, "nothing left behind");
}

#[test]
fn a_dropped_package_cannot_replace_an_extension_in_use() {
    let (_guard, paths) = temp_root("in-use");
    install_file(&paths, &package(&paths.root, "0.1.0", true), |_| true).unwrap();
    let error = install_file(&paths, &package(&paths.root, "0.2.0", true), |id| id != "nereus").unwrap_err();
    assert!(error.contains("is in use"), "{error}");
    assert_eq!(load_installed(&paths)[0].manifest.version, "0.1.0");
}

#[test]
fn a_file_that_is_not_a_package_is_refused() {
    let (_guard, paths) = temp_root("junk");
    let junk = paths.root.join("song.fext");
    fs::write(&junk, b"just some bytes").unwrap();
    assert_eq!(install_file(&paths, &junk, |_| true).unwrap_err(), "This is not a Flacora extension package");
}

#[test]
fn packages_with_symlinks_or_excessive_size_are_rejected() {
    let (_guard, paths) = temp_root("zip-security");
    let symlink_pkg = paths.root.join("symlink.fext");
    {
        let mut zip = zip::ZipWriter::new(File::create(&symlink_pkg).unwrap());
        zip.add_symlink("nereus.exe", "/bin/sh", zip::write::SimpleFileOptions::default()).unwrap();
        zip.finish().unwrap();
    }
    let error = install_file(&paths, &symlink_pkg, |_| true).unwrap_err();
    assert!(error.contains("symbolic link"), "{error}");

    let big_pkg = paths.root.join("big.fext");
    {
        let mut zip = zip::ZipWriter::new(File::create(&big_pkg).unwrap());
        zip.start_file("payload.bin", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(&[0u8; 64]).unwrap();
        zip.finish().unwrap();
    }
    let target = paths.root.join("out");
    let error = unpack_with_limits(&big_pkg, &target, 10, 32).unwrap_err();
    assert!(error.contains("maximum allowed size"), "{error}");

    let many_pkg = paths.root.join("many.fext");
    {
        let mut zip = zip::ZipWriter::new(File::create(&many_pkg).unwrap());
        for i in 0..5 {
            zip.start_file(format!("f{i}.txt"), zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(b"x").unwrap();
        }
        zip.finish().unwrap();
    }
    let error = unpack_with_limits(&many_pkg, &paths.root.join("out2"), 3, 1024).unwrap_err();
    assert!(error.contains("too many files"), "{error}");

    let reserved_pkg = paths.root.join("reserved.fext");
    {
        let mut zip = zip::ZipWriter::new(File::create(&reserved_pkg).unwrap());
        zip.start_file("CON.txt", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"x").unwrap();
        zip.finish().unwrap();
    }
    let error = unpack_with_limits(&reserved_pkg, &paths.root.join("out3"), 10, 1024).unwrap_err();
    assert!(error.contains("unsafe path"), "{error}");
}

#[test]
fn settings_clamp_concurrency_and_ignore_empty_output() {
    let (_guard, paths) = temp_root("concurrency");
    fs::write(paths.settings(), r#"{"output":"   ","max_concurrent_jobs":99}"#).unwrap();
    let settings = load_settings(&paths);
    assert_eq!(settings.output, default_output());
    assert_eq!(settings.max_concurrent_jobs, 4);

    let stale = paths.extensions().join(".import-abandoned");
    fs::create_dir_all(&stale).unwrap();
    cleanup_stale_temps(&paths);
    assert!(!stale.exists());
}

#[test]
fn installed_browser_prefers_newest_version() {
    let (_guard, paths) = temp_root("browser-order");
    for version in ["140.0.1.0", "145.0.7632.159.7", "142.0.5.0"] {
        let exe = paths.browser().join(format!("chromium-{version}")).join(CLOAKBROWSER_EXECUTABLE);
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(exe, b"bin").unwrap();
    }
    assert_eq!(installed_browser(&paths.browser()), Some("145.0.7632.159.7".into()));
}

#[test]
fn renamed_packages_replace_idle_installs_and_preserve_data_without_duplicate_folders() {
    let (_guard,paths)=temp_root("identity-migration");
    let mut previous=crate::fixtures::manifest_json("hera").clone();previous["id"]="previous-downloader".into();previous["name"]="Previous Downloader".into();
    let old=package_with_manifest(&paths.root,"previous",&previous.to_string(),true);install_file(&paths,&old,|_|true).unwrap();
    fs::create_dir_all(paths.data("previous-downloader")).unwrap();fs::write(paths.data("previous-downloader").join("session.json"),b"retained-session").unwrap();
    let mut current=crate::fixtures::manifest_json("hera").clone();current["legacy_fingerprints"]=serde_json::json!([extensions::identity_fingerprint("previous-downloader")]);
    let invalid=package_with_manifest(&paths.root,"incomplete",&current.to_string(),false);
    assert!(install_file(&paths,&invalid,|_|true).is_err());assert!(paths.extension("previous-downloader").exists());
    let updated=package_with_manifest(&paths.root,"hera",&current.to_string(),true);
    assert!(install_file(&paths,&updated,|id|id!="previous-downloader").is_err());assert!(paths.data("previous-downloader").exists());
    let installed=install_file(&paths,&updated,|_|true).unwrap();
    assert_eq!(installed.manifest.id,"hera");assert_eq!(load_installed(&paths).len(),1);
    assert!(!paths.extension("previous-downloader").exists());assert!(!paths.data("previous-downloader").exists());
    assert_eq!(fs::read(paths.data("hera").join("session.json")).unwrap(),b"retained-session");
    assert!(install_file(&paths,&old,|_|true).unwrap_err().contains("Use the installed Hera"));
    assert_eq!(fs::read_dir(paths.extensions()).unwrap().count(),1);
}

#[test]
fn data_conflicts_are_preserved_and_an_uncommitted_migration_rolls_back() {
    let (_guard,paths)=temp_root("migration-rollback");
    let mut manifest=crate::fixtures::manifest("hera");manifest.legacy_fingerprints=vec![extensions::identity_fingerprint("previous-downloader")];
    for id in ["previous-downloader","hera"] {fs::create_dir_all(paths.data(id)).unwrap();fs::write(paths.data(id).join("session.json"),id).unwrap();}
    fs::create_dir_all(paths.extensions()).unwrap();
    {let _migration=crate::migration::InstallMigration::stage(&paths,&manifest).unwrap();assert!(!paths.data("previous-downloader").exists());}
    assert!(paths.data("previous-downloader").exists());
    crate::migration::InstallMigration::stage(&paths,&manifest).unwrap().commit();
    assert!(!paths.data("previous-downloader").exists());assert_eq!(fs::read_to_string(paths.data("hera").join("session.json")).unwrap(),"hera");
    let recovered=fs::read_dir(paths.data("hera")).unwrap().flatten().find(|entry|entry.file_name().to_string_lossy().starts_with("recovered-")).unwrap();
    assert_eq!(fs::read_to_string(recovered.path().join("session.json")).unwrap(),"previous-downloader");
}

#[test]
fn previous_display_names_do_not_claim_an_unrelated_installation_id() {
    let (_guard,paths)=temp_root("migration-labels");
    let mut existing=crate::fixtures::manifest_json("hera").clone();existing["id"]="other-downloader".into();
    let other=package_with_manifest(&paths.root,"other",&existing.to_string(),true);install_file(&paths,&other,|_|true).unwrap();
    let mut current=crate::fixtures::manifest_json("hera").clone();current["legacy_name_fingerprints"]=serde_json::json!([extensions::identity_fingerprint("Other-Downloader")]);
    let replacement=package_with_manifest(&paths.root,"replacement",&current.to_string(),true);install_file(&paths,&replacement,|_|true).unwrap();
    assert!(paths.extension("other-downloader").exists());assert!(paths.extension("hera").exists());assert_eq!(load_installed(&paths).len(),2);
}

#[test]
fn the_volume_is_kept_and_stays_in_range() {
    let (_guard, paths) = temp_root("volume");
    assert_eq!(load_settings(&paths).volume, DEFAULT_VOLUME);
    save_settings(&paths, &Settings { volume: 1.0, ..Settings::default() }).unwrap();
    assert_eq!(load_settings(&paths).volume, 1.0);
    fs::write(paths.settings(), r#"{"volume":7}"#).unwrap();
    assert_eq!(load_settings(&paths).volume, 1.0);
}
