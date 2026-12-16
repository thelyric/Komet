use crate::komet::{geometry::DEFAULT_METEOR_DURATION_MS, strings::Text};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
use windows::{
    Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW},
    core::PCWSTR,
};

pub const TINT_OPACITY_LIMITS: (u32, u32) = (5, 100);
pub const METEOR_SPEED_LIMITS: (u32, u32) = (25, 250);
pub const METEOR_DURATION_LIMITS: (u32, u32) = (300, 5000);

pub fn google_search(query: &str) -> String {
    use std::fmt::Write;
    let mut url = String::from("https://www.google.com/search?q=");
    for byte in query.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            url.push(char::from(byte));
        } else {
            let _ = write!(url, "%{byte:02X}");
        }
    }
    url
}

pub fn root() -> PathBuf {
    std::env::var_os("KOMET_DATA")
        .or_else(|| std::env::var_os("NEXO_DATA"))
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::config::data_dir().join("komet"))
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    pub shortcuts: bool,
    pub shortcut: Option<String>,
    pub replace_start: Option<bool>,
    pub language: Option<String>,
    pub portable_paths: Option<Vec<PathBuf>>,
}

/// Bring forward the user's profile on first use.
pub fn import_legacy(root: &Path) {
    if root.exists()
        || std::env::var_os("KOMET_DATA").is_some()
        || std::env::var_os("NEXO_DATA").is_some()
    {
        return;
    }
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return;
    };
    let legacy = PathBuf::from(appdata).join("Nexo");
    for name in ["launcher.ini", "glass.json", "launches.json"] {
        let source = legacy.join(name);
        if source.is_file()
            && let Err(error) = fs::create_dir_all(root).and_then(|()| {
                if name == "launches.json" {
                    crate::kept::write(&root.join(name), fs::read(source)?)
                } else {
                    fs::copy(source, root.join(name)).map(drop)
                }
            })
        {
            crate::log::debug(&format!("Komet profile import: {error}"));
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub language: usize,
    pub shortcut: String,
    pub replace_start: bool,
    pub portable_paths: Vec<PathBuf>,
}
impl Config {
    pub fn with_options(mut self, options: &Options) -> Self {
        if let Some(shortcut) = &options.shortcut {
            self.shortcut.clone_from(shortcut);
        }
        if let Some(replace_start) = options.replace_start {
            self.replace_start = replace_start;
        }
        if let Some(language) = &options.language {
            self.language = language_index(language);
        }
        if let Some(paths) = &options.portable_paths {
            self.portable_paths.clone_from(paths);
        }
        self
    }

    pub fn load(root: &Path) -> Self {
        let path = root.join("launcher.ini");
        let mut config = Self {
            language: 0,
            shortcut: "Win".into(),
            replace_start: false,
            portable_paths: Vec::new(),
        };
        if let Ok(text) = fs::read_to_string(&path) {
            for line in text.trim_start_matches('\u{feff}').lines() {
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                match key.trim().to_ascii_lowercase().as_str() {
                    "language" => config.language = language_index(value.trim()),
                    "shortcut" => config.shortcut = value.trim().into(),
                    "replacestart" => {
                        config.replace_start = value.trim().eq_ignore_ascii_case("true")
                    }
                    "portablepaths" | "scanpaths" => {
                        config.portable_paths.extend(parse_paths(value));
                    }
                    _ => (),
                }
            }
        }
        config
    }
    pub fn text(&self, text: Text) -> &'static str {
        text[self.language]
    }
}

fn language_index(code: &str) -> usize {
    match code.to_ascii_lowercase().as_str() {
        "es" => 1,
        "vi" => 2,
        _ => 0,
    }
}

pub fn parse_paths(raw: &str) -> Vec<PathBuf> {
    raw.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect()
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum Material {
    #[default]
    Standard,
    Glass,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum ColorTheme {
    #[default]
    System,
    Light,
    Dark,
    Graphite,
    Porcelain,
    Linen,
    Pixel,
    #[serde(alias = "Material UI")]
    MaterialUI,
    Coder,
    #[serde(alias = "Gay Mode")]
    GayMode,
}
impl ColorTheme {
    pub const ALL: [Self; 10] = [
        Self::System,
        Self::Light,
        Self::Dark,
        Self::Graphite,
        Self::Porcelain,
        Self::Linen,
        Self::Pixel,
        Self::MaterialUI,
        Self::Coder,
        Self::GayMode,
    ];

    pub fn is_light(self, system_light: bool) -> bool {
        match self {
            Self::System | Self::Pixel => system_light,
            Self::Light | Self::Porcelain | Self::Linen | Self::MaterialUI => true,
            Self::Dark | Self::Graphite | Self::Coder | Self::GayMode => false,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Appearance {
    pub opacity: u32,
    pub blur: u32,
    pub radius: u32,
    pub radius_percent: Option<u32>,
    pub shine: bool,
    pub meteor_speed: u32,
    pub meteor_duration_ms: u32,
    pub show_clock: bool,
    pub run_as_admin: bool,
    pub width: u32,
    pub input_size: u32,
    pub rim: u32,
    pub material: Material,
    pub color_theme: ColorTheme,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            opacity: 42,
            blur: 75,
            radius: 28,
            radius_percent: None,
            shine: true,
            meteor_speed: 100,
            meteor_duration_ms: DEFAULT_METEOR_DURATION_MS,
            show_clock: true,
            run_as_admin: !crate::store::STORE,
            width: 620,
            input_size: 62,
            rim: 30,
            material: Material::Standard,
            color_theme: ColorTheme::System,
        }
    }
}
impl Appearance {
    pub fn roundness(&self) -> u32 {
        self.radius_percent.unwrap_or(self.radius * 2).min(100)
    }
    pub fn set_roundness(&mut self, value: u32) {
        self.radius_percent = Some(value);
        self.radius = value.div_ceil(2);
    }

    pub fn load(root: &Path) -> Self {
        let mut value: Self = read(&root.join("glass.json")).unwrap_or_default();
        let (min_opacity, max_opacity) = TINT_OPACITY_LIMITS;
        value.opacity = value.opacity.clamp(min_opacity, max_opacity);
        value.blur = value.blur.min(100);
        value.radius = value.radius.min(50);
        value.width = value.width.clamp(380, 1000);
        value.input_size = value.input_size.clamp(48, 80);
        value.rim = value.rim.min(100);
        value.meteor_speed = value
            .meteor_speed
            .clamp(METEOR_SPEED_LIMITS.0, METEOR_SPEED_LIMITS.1);
        value.meteor_duration_ms = value
            .meteor_duration_ms
            .clamp(METEOR_DURATION_LIMITS.0, METEOR_DURATION_LIMITS.1);
        value
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct App {
    pub id: String,
    pub name: String,
    #[serde(skip)]
    pub key: String,
    #[serde(default)]
    pub builtin: bool,
}
impl App {
    pub fn is_page(&self) -> bool {
        self.id.starts_with("ms-settings:")
            || self.id.starts_with(crate::komet::pages::CONTROL)
            || self
                .id
                .eq_ignore_ascii_case(crate::komet::pages::SETTINGS_ICON)
            || self
                .id
                .eq_ignore_ascii_case("Microsoft.Windows.ControlPanel")
    }
}

pub fn normalize(s: &str) -> String {
    s.trim()
        .nfd()
        .filter(|&c| !is_combining_mark(c))
        .flat_map(|c| {
            if c == 'đ' || c == 'Đ' {
                'd'.to_lowercase()
            } else {
                c.to_lowercase()
            }
        })
        .collect()
}
fn score(name: &str, needle: &str, page: bool) -> Option<(i32, i32)> {
    // Name and word prefixes compete on usage. Prefer the name prefix on ties.
    let (tier, rank) = if name == needle {
        (3, 1000)
    } else if name.starts_with(needle) {
        (2, 620)
    } else if name
        .match_indices(needle)
        .any(|(i, _)| !name[..i].ends_with(char::is_alphanumeric))
    {
        (2, 550)
    } else if name.contains(needle) {
        (1, 420)
    } else if page {
        // Long task descriptions create many accidental subsequence matches.
        // Allow abbreviated words ("edit env") but require actual word starts.
        let mut words = name.split_whitespace();
        if !needle.contains(' ')
            || !needle
                .split_whitespace()
                .all(|part| words.any(|w| w.starts_with(part)))
        {
            return None;
        }
        (1, 400)
    } else {
        let mut next = 0;
        let mut first = None;
        let mut boundaries = 0;
        for c in needle.chars() {
            let hit = next + name[next..].find(c)?;
            if !name[..hit].ends_with(char::is_alphanumeric) {
                boundaries += 1;
            }
            first.get_or_insert(hit);
            next = hit + c.len_utf8();
        }
        (
            0,
            250 + (boundaries * 15).min(70) - (next - first? - needle.len()).min(80) as i32,
        )
    };
    Some((
        tier,
        rank - (name.len().saturating_sub(needle.len())).min(40) as i32,
    ))
}
pub fn search(
    apps: &[App],
    counts: &HashMap<String, u32>,
    query: &str,
    limit: usize,
) -> Vec<usize> {
    let query = normalize(query);
    if query.is_empty() || limit == 0 {
        return Vec::new();
    }
    let mut programs = Vec::with_capacity(limit + 1);
    let mut pages = Vec::with_capacity(limit + 1);
    let mut program_count = 0;
    for (i, app) in apps.iter().enumerate() {
        let page = app.is_page();
        let best = app
            .key
            .split('|')
            .filter_map(|key| score(key, &query, page))
            .max();
        if let Some((tier, score)) = best {
            let uses = counts.get(&app.id).copied().unwrap_or(0);
            // Apps win within a match tier. Settings use frequency only to break ties.
            let rating = (tier, !page, if page { 0 } else { uses }, score, uses);
            let hit = (Reverse(rating), &app.key, i);
            let matches = if page {
                &mut pages
            } else {
                program_count += 1;
                &mut programs
            };
            let at = matches.partition_point(|entry| *entry < hit);
            if at < limit {
                matches.insert(at, hit);
                if matches.len() > limit {
                    matches.pop();
                }
            }
        }
    }
    // Keep the best apps even if many settings scored above the display cutoff.
    pages.truncate(match program_count {
        0 => limit,
        1..=2 => 3,
        3..=6 => 2,
        _ => 1,
    });
    programs.extend(pages);
    programs.sort_unstable();
    programs
        .into_iter()
        .take(limit)
        .map(|(_, _, i)| i)
        .collect()
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct UseCount {
    pub key: String,
    pub value: u32,
}
#[derive(Deserialize)]
struct Legacy {
    #[serde(rename = "Uses")]
    uses: Option<Vec<UseCount>>,
}
pub fn history(root: &Path) -> HashMap<String, u32> {
    read::<Vec<UseCount>>(&root.join("launches.json"))
        .or_else(|| read::<Legacy>(&root.join("prefs.json")).and_then(|p| p.uses))
        .unwrap_or_default()
        .into_iter()
        .map(|u| (u.key, u.value))
        .collect()
}

pub fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = crate::kept::read(path).ok()?;
    serde_json::from_slice(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(&bytes)).ok()
}

pub fn save<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let tmp = path.with_extension("rust-new");
    let contents = serde_json::to_vec(value)?;
    fs::write(&tmp, contents)?;
    let source: Vec<_> = tmp.as_os_str().encode_wide().chain([0]).collect();
    let target: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    // Replace the completed file without deleting the previous preferences first.
    unsafe {
        MoveFileExW(
            PCWSTR(source.as_ptr()),
            PCWSTR(target.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(std::io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: String, name: &str) -> App {
        App {
            id,
            name: name.into(),
            key: normalize(name),
            builtin: false,
        }
    }

    #[test]
    fn settings_budget_depends_on_matching_apps_and_respects_the_display_limit() {
        let mut apps: Vec<_> = (0..8)
            .map(|n| entry(format!("ms-settings:{n}"), &format!("Test {n}")))
            .collect();
        apps.push(entry("unrelated".into(), "Browser"));
        let counts = HashMap::from([("ms-settings:0".into(), 100)]);
        for (n, expected) in [
            (0, 8),
            (1, 3),
            (2, 3),
            (3, 2),
            (4, 2),
            (5, 2),
            (6, 2),
            (7, 1),
            (8, 0),
        ] {
            if n > 0 {
                apps.push(entry(format!("program{n}"), &format!("Test app {n}")));
            }
            let hits = search(&apps, &counts, "test", 8);
            assert_eq!(hits.len(), n + expected);
            assert!(hits[..n].iter().all(|&i| !apps[i].is_page()));
            assert!(hits[n..].iter().all(|&i| apps[i].is_page()));
            assert_eq!(search(&apps, &counts, "test", 2), hits[..2]);
        }
        assert!(search(&apps, &counts, "test", 0).is_empty());
        assert!(entry(crate::komet::pages::SETTINGS_ICON.into(), "Settings").is_page());
        assert!(entry("Microsoft.Windows.ControlPanel".into(), "Control Panel").is_page());
        assert!(!entry("WSL".into(), "WSL Settings").is_page());
    }

    #[test]
    fn stronger_settings_cannot_crowd_out_all_the_apps() {
        let mut apps: Vec<_> = (0..8)
            .map(|n| entry(format!("ms-settings:{n}"), &format!("View {n}")))
            .collect();
        apps.extend((0..8).map(|n| entry(format!("app{n}"), &format!("Preview {n}"))));
        let hits = search(&apps, &HashMap::new(), "view", 4);
        assert_eq!(hits, [0, 8, 9, 10]);
    }

    #[test]
    fn environment_task_beats_fuzzy_apps_and_supports_localized_search() {
        let mut apps = vec![
            entry("viewer".into(), "Event Viewer"),
            entry(
                format!("{}\\user", crate::komet::pages::CONTROL),
                "Edit environment variables for your account",
            ),
        ];
        crate::komet::pages::append(&mut apps, 0);
        let counts = HashMap::from([("viewer".into(), 100)]);
        for query in [
            "envi",
            "env var",
            "system env",
            "bien moi truong",
            "variables de entorno",
        ] {
            let hits = search(&apps, &counts, query, 8);
            assert!(
                apps[hits[0]]
                    .name
                    .starts_with("Edit the system environment variables"),
                "{query}"
            );
        }
        let hits = search(&apps, &counts, "envi", 8);
        assert_eq!(&hits[1..], &[1, 0]);
        assert!(
            hits.iter()
                .all(|&i| !apps[i].is_page() || apps[i].name.contains("environment"))
        );
    }

    #[test]
    fn frequent_word_prefix_beats_less_used_name_prefixes() {
        let apps: Vec<_> = [
            "Camera",
            "Command Prompt",
            "Discord",
            "Google Chrome",
            "Microsoft Code",
        ]
        .into_iter()
        .map(|name| App {
            id: name.into(),
            name: name.into(),
            key: normalize(name),
            builtin: false,
        })
        .collect();
        let mut counts = HashMap::new();
        assert_eq!(search(&apps, &counts, "c", 1), [0]);
        counts.insert("Command Prompt".into(), 3);
        counts.insert("Google Chrome".into(), 5);
        counts.insert("Discord".into(), 100);
        assert_eq!(search(&apps, &counts, "C", 2), [3, 1]);
        assert_eq!(search(&apps, &counts, "ch", 1), [3]);
        counts.insert("Microsoft Code".into(), 6);
        assert_eq!(search(&apps, &counts, "c", 1), [4]);
        assert_eq!(search(&apps, &counts, "camera", 1), [0]);
    }

    #[test]
    fn favourites_stay_below_exact_matches_and_pages_have_aliases() {
        let mut apps: Vec<_> = ["alpha", "alpha plus", "alpha studio"]
            .into_iter()
            .map(|s| App {
                id: s.into(),
                name: s.into(),
                key: s.into(),
                builtin: false,
            })
            .collect();
        let counts = HashMap::from([("alpha studio".into(), 15)]);
        assert_eq!(search(&apps, &counts, "alpha", 3), [0, 2, 1]);
        assert!(search(&apps, &counts, "", 3).is_empty());
        crate::komet::pages::append(&mut apps, 2);
        for query in ["man hinh", "Display", "Pantalla"] {
            assert_eq!(
                apps[search(&apps, &counts, query, 1)[0]].id,
                "ms-settings:display"
            );
        }
    }
    #[test]
    fn preserves_five_percent_tint_on_reload() -> std::io::Result<()> {
        let root = std::env::temp_dir().join(format!("Komet-tint-{}", std::process::id()));
        fs::create_dir(&root)?;
        let path = root.join("glass.json");
        let value = Appearance {
            opacity: 5,
            ..Appearance::default()
        };
        save(&path, &value)?;
        let loaded = Appearance::load(&root);
        fs::remove_file(path)?;
        fs::remove_dir(root)?;
        assert_eq!(crate::komet::ui::Action::Opacity.limits(), Some((5, 100)));
        assert_eq!(loaded.opacity, 5);
        Ok(())
    }

    #[test]
    fn desktop_appearance_requests_administrator_by_default_and_respects_opt_out() {
        let existing: Appearance = serde_json::from_str(r#"{"Opacity":50}"#).unwrap();
        let opted_out: Appearance = serde_json::from_str(r#"{"RunAsAdmin":false}"#).unwrap();
        assert_eq!(existing.run_as_admin, !crate::store::STORE);
        assert!(!opted_out.run_as_admin);
    }

    #[test]
    fn preserves_legacy_appearance_and_ranks_normalized_names() {
        let mut value: Appearance = serde_json::from_str(
            r#"{"Radius":29,"Opacity":96,"Width":853,"InputSize":64,"Shine":true}"#,
        )
        .unwrap();
        assert_eq!(value.roundness(), 58);
        assert_eq!(
            (value.width, value.opacity, value.input_size),
            (853, 96, 64)
        );
        assert_eq!(value.material, Material::Standard);
        value.set_roundness(73);
        let stored = serde_json::to_value(value).unwrap();
        assert_eq!(stored["RadiusPercent"], 73);
        assert_eq!(stored["Radius"], 37);
        assert_eq!(normalize("\u{0110}I\u{1ec6}N"), "dien");
        assert_eq!(
            google_search("a & bé"),
            "https://www.google.com/search?q=a%20%26%20b%C3%A9"
        );
        assert!(score("dien", "dien", false) > score("dien thoai", "dien", false));
    }

    #[test]
    fn loads_portable_paths_from_config() -> std::io::Result<()> {
        let root = std::env::temp_dir().join(format!("Komet-cfg-{}", std::process::id()));
        fs::create_dir_all(&root)?;
        let ini = root.join("launcher.ini");
        fs::write(
            &ini,
            "language=vi\r\nportablePaths=D:\\Portable; E:\\Apps ; \r\n",
        )?;
        let cfg = Config::load(&root);
        fs::remove_file(ini)?;
        fs::remove_dir(root)?;
        assert_eq!(cfg.language, 2);
        assert_eq!(
            cfg.portable_paths,
            vec![PathBuf::from("D:\\Portable"), PathBuf::from("E:\\Apps")]
        );
        Ok(())
    }
}
