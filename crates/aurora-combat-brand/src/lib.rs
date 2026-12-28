//! Shared application identity, adapted from Cypher's product identity crate.
pub const PRODUCT: &str = "Aurora Combat";
pub const APP_ID: &str = "org.aurora-combat.AuroraCombat";
pub const EXE: &str = if cfg!(windows) { "aurora-combat.exe" } else { "aurora-combat" };
pub const CACHE: &str = "AuroraCombatCache";
pub const GITHUB: &str = "https://github.com/samr9200/Aurora-Combat";
pub const RELEASES: &str = "https://api.github.com/repos/samr9200/Aurora-Combat/releases?per_page=100";
pub const RELEASE_PAGE: &str = "https://github.com/samr9200/Aurora-Combat/releases";
pub const DOWNLOADS: &str = "https://github.com/samr9200/Aurora-Combat/releases/download";
pub const ISSUES: &str = "https://github.com/samr9200/Aurora-Combat/issues";
pub const ISSUE_API: &str = "https://api.github.com/repos/samr9200/Aurora-Combat/issues";
pub const NEW_ISSUE: &str = "https://github.com/samr9200/Aurora-Combat/issues/new/choose";
pub const WIKI: &str = "https://github.com/samr9200/Aurora-Combat/blob/HEAD/docs/COMBAT.md";
pub const RAW_FILES: &str = "https://raw.githubusercontent.com/samr9200/Aurora-Combat/";
pub const NEWS_FEED: &str = "https://raw.githubusercontent.com/samr9200/Aurora-Combat/HEAD/news/combat/";
pub const PRIVACY_POLICY: &str = "https://github.com/samr9200/Aurora-Combat/blob/HEAD/docs/COMBAT.md#privacy";
pub const WEBSITE: &str = "";
pub const DISCORD: &str = "";

pub fn project_dirs() -> Option<directories::ProjectDirs> {
    directories::ProjectDirs::from("org", "aurora-combat", "AuroraCombat")
}

pub fn legacy_preferences(data: &[u8]) -> Option<Vec<u8>> {
    let mut value: serde_json::Value = serde_json::from_slice(data).ok()?;
    let fields = value.as_object_mut()?;
    // Carry forward only preferences supported by the standalone viewer.
    fields.get_mut("combat")?.as_object_mut()?.retain(|name, _| {
        matches!(
            name.as_str(),
            "bullet_travel"
                | "battle_hardware"
                | "hitmarkers"
                | "damage_reports"
                | "kill_feed"
                | "rez_queue"
                | "feed_position"
                | "feed_right"
                | "feed_scale"
                | "feed_opacity"
                | "feed_duration"
                | "feed_entries"
                | "feed_icons"
                | "feed_damage"
                | "feed_names"
                | "damage_icons"
                | "hud_scale"
                | "hud_opacity"
                | "hit_duration"
                | "damage_duration"
        )
    });
    // The old profile was shared. Only import personalisation, never paths or account data.
    fields.retain(|name, _| {
        matches!(
            name.as_str(),
            "settings_version"
                | "combat"
                | "group_colors"
                | "crosshair"
                | "camera"
                | "camera_views"
                | "camera_shots"
                | "interface_colors"
                | "colors"
                | "font"
                | "font_scale"
                | "language"
                | "window_width"
                | "window_height"
                | "window_maximized"
                | "window_x"
                | "window_y"
                | "snap_windows"
                | "background_fps_cap"
                | "background_fps_limit"
                | "ui_scale"
        )
    });
    serde_json::to_vec_pretty(&value).ok()
}

#[test]
fn combat_identity_isolated() {
    let ours = project_dirs().unwrap();
    for (org, name) in [("Aurora", "AuroraViewer"), ("Cypher", "CypherViewer")] {
        let other = directories::ProjectDirs::from("org", org, name).unwrap();
        assert_ne!(ours.config_dir(), other.config_dir());
        assert_ne!(ours.cache_dir(), other.cache_dir());
        assert_ne!(ours.data_local_dir(), other.data_local_dir());
    }
    let old = br#"{"combat":{"hitmarkers":true,"unsupported":true},"interface_colors":{},"cache_dir":"old","accounts":[]}"#;
    let migrated: serde_json::Value = serde_json::from_slice(&legacy_preferences(old).unwrap()).unwrap();
    assert_eq!(migrated, serde_json::json!({"combat":{"hitmarkers":true},"interface_colors":{}}));
    assert!(legacy_preferences(b"{}").is_none());
}

/// Publish once without replacing a concurrent first launch's settings.
pub fn import_preferences(old: &std::path::Path, new: &std::path::Path) -> std::io::Result<()> {
    use std::fs;
    if new.try_exists()? || !old.try_exists()? {
        return Ok(());
    }
    let Some(bytes) = legacy_preferences(&fs::read(old)?) else {
        return Ok(());
    };
    let dir = new.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!(".combat-import-{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&temp)?;
    let result = (|| {
        use std::io::Write;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        match fs::hard_link(&temp, new) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            other => other,
        }
    })();
    let _ = fs::remove_file(temp);
    result
}

#[test]
fn combat_identity_migration_preserves_both_profiles() {
    let dir = std::env::temp_dir().join(format!(
        "combat-migration-{}-{:?}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let old = dir.join("old.json");
    let new = dir.join("new.json");
    let original = br#"{"combat":{},"accounts":[]}"#;
    std::fs::write(&old, original).unwrap();
    import_preferences(&old, &new).unwrap();
    assert_eq!(std::fs::read(&new).unwrap(), legacy_preferences(original).unwrap());
    std::fs::write(&new, b"{}").unwrap();
    import_preferences(&old, &new).unwrap();
    assert_eq!(std::fs::read(&new).unwrap(), b"{}");
    assert_eq!(std::fs::read(&old).unwrap(), original);
    std::fs::remove_dir_all(dir).unwrap();
}
