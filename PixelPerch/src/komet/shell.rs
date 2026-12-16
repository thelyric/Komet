use crate::komet::{
    audio::{AppVolume, Mixer},
    data::{self, App, Appearance, UseCount, normalize},
};
use std::{
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, SystemTime},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, PROPERTYKEY, SIZE, WPARAM},
        Graphics::Gdi::*,
        Media::Audio::{Endpoints::IAudioEndpointVolume, *},
        Storage::FileSystem::{GetDriveTypeW, GetLogicalDriveStringsW},
        System::Com::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{GUID, HSTRING, Interface, PCSTR, PCWSTR, PSTR, Result, w},
};

pub const READY: u32 = WM_APP + 2;
pub struct Icon {
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
}
pub enum CatalogWork {
    Refresh(data::Config),
    Icons(Vec<String>),
}
pub enum Work {
    Save(Appearance),
    Launch(String),
    AppAction(String, AppAction),
    OpenUrl(String),
    Audio(Option<f32>, Option<bool>),
    ReadMixer(u64),
    SetAppVolume(u64, Option<u32>, Option<bool>),
    CloseMixer,
    Autostart(Option<bool>, bool),
    Elevate(Appearance),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppAction {
    RunAsAdmin,
    OpenLocation,
    Uninstall,
}
pub enum Event {
    Apps(Vec<App>),
    History(HashMap<String, u32>),
    Icon(String, Option<Icon>),
    Launch(bool),
    AppAction(bool),
    Audio(Option<(f32, bool)>),
    Mixer(u64, Option<Vec<AppVolume>>),
    SaveFailed,
    Autostart(bool, bool),
    ElevationFinished(bool),
}
pub struct Worker {
    commands: Option<Sender<Work>>,
    catalog: Option<Sender<CatalogWork>>,
    pub events: Receiver<Event>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Worker {
    pub fn start(hwnd: HWND, root: PathBuf) -> std::io::Result<Self> {
        let (request, work) = mpsc::channel();
        let (catalog, catalog_work) = mpsc::channel();
        let (events, output) = mpsc::channel();
        let hwnd = hwnd.0 as usize;
        let catalog_root = root.clone();
        let catalog_events = events.clone();
        // A slow Shell icon provider or AppsFolder scan must not hold up a launch.
        // The catalog only owns replaceable caches, so it doesn't hold up shutdown either.
        drop(shell_thread("Application catalog", move || {
            catalog_worker(&catalog_root, catalog_work, |event| {
                post_event(hwnd, &catalog_events, event);
            });
        })?);
        let thread = shell_thread("Launcher commands", move || {
            command_worker(HWND(hwnd as _), &root, work, |event| {
                post_event(hwnd, &events, event);
            });
        })?;
        Ok(Self {
            commands: Some(request),
            catalog: Some(catalog),
            events: output,
            thread: Some(thread),
        })
    }
    pub fn finish(&mut self) {
        self.catalog.take();
        self.commands.take();
        if let Some(thread) = self.thread.take() {
            let deadline = std::time::Instant::now() + Duration::from_millis(400);
            while !thread.is_finished() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(8));
            }
            if thread.is_finished() {
                let _ = thread.join();
            }
        }
    }
    pub fn request(&self, work: Work) {
        if let Some(sender) = &self.commands {
            let _ = sender.send(work);
        }
    }
    pub fn request_catalog(&self, work: CatalogWork) {
        if let Some(sender) = &self.catalog {
            let _ = sender.send(work);
        }
    }
}

fn shell_thread(
    name: &str,
    run: impl FnOnce() + Send + 'static,
) -> std::io::Result<thread::JoinHandle<()>> {
    thread::Builder::new()
        .name(name.into())
        .spawn(move || unsafe {
            if CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok() {
                run();
                CoUninitialize();
            }
        })
}

fn post_event(hwnd: usize, events: &Sender<Event>, event: Event) {
    if events.send(event).is_ok() {
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd as _)), READY, WPARAM(0), LPARAM(0));
        }
    }
}

fn catalog_worker(root: &Path, work: Receiver<CatalogWork>, emit: impl Fn(Event)) {
    let index = root.join("applications.json");
    // Make the built-in Settings catalog searchable even before the first scan.
    emit(Event::Apps(prepare(data::read(&index).unwrap_or_default())));
    while let Ok(job) = work.recv() {
        match job {
            CatalogWork::Refresh(config) => {
                if let Ok(apps) = scan(&config) {
                    let _ = crate::kept::save(&index, &apps);
                    emit(Event::Apps(prepare(apps)));
                }
            }
            CatalogWork::Icons(ids) => {
                for id in ids {
                    let icon = cached_icon(root, &id);
                    emit(Event::Icon(id, icon));
                }
            }
        }
    }
}

fn command_worker(hwnd: HWND, root: &Path, work: Receiver<Work>, emit: impl Fn(Event)) {
    let mut history = data::history(root);
    let mut mixer = Mixer::default();
    emit(Event::History(history.clone()));
    while let Ok(job) = work.recv() {
        match job {
            Work::Save(appearance) => {
                if data::save(&root.join("glass.json"), &appearance).is_err() {
                    emit(Event::SaveFailed);
                }
            }
            Work::Launch(id) => {
                let opened = if id.starts_with(crate::komet::pages::TASKS) {
                    open_task(hwnd, &id).unwrap_or(false)
                } else {
                    open(hwnd, &crate::komet::pages::target(&id))
                };
                emit(Event::Launch(opened));
                if opened {
                    let count = history.entry(id).or_default();
                    *count = count.saturating_add(1);
                    let entries: Vec<_> = history
                        .iter()
                        .map(|(key, &value)| UseCount {
                            key: key.clone(),
                            value,
                        })
                        .collect();
                    emit(Event::History(history.clone()));
                    let _ = crate::kept::save(&root.join("launches.json"), &entries);
                }
            }
            Work::OpenUrl(url) => emit(Event::Launch(open(hwnd, &url))),
            Work::AppAction(id, action) => emit(Event::AppAction(app_action(hwnd, &id, action))),
            Work::Audio(level, mute) => emit(Event::Audio(volume(level, mute).ok())),
            Work::ReadMixer(revision) => emit(Event::Mixer(revision, mixer.read().ok())),
            Work::SetAppVolume(id, level, mute) => mixer.set(id, level, mute),
            Work::CloseMixer => mixer.clear(),
            Work::Autostart(change, admin) => {
                let (enabled, failed) = crate::komet::startup::update(change, admin);
                emit(Event::Autostart(enabled, failed));
            }
            Work::Elevate(mut prefs) => {
                let relaunched = crate::komet::platform::relaunch_as_admin(hwnd);
                if relaunched {
                    prefs.run_as_admin = true;
                    if data::save(&root.join("glass.json"), &prefs).is_err() {
                        emit(Event::SaveFailed);
                    }
                }
                emit(Event::ElevationFinished(relaunched));
            }
        }
    }
}

fn open(hwnd: HWND, target: &str) -> bool {
    execute(hwnd, target, w!("open"))
}

fn execute(hwnd: HWND, target: &str, verb: PCWSTR) -> bool {
    let dir = Path::new(target)
        .is_absolute()
        .then(|| Path::new(target).parent())
        .flatten()
        .map(|p| HSTRING::from(p.as_os_str()));
    unsafe {
        ShellExecuteW(
            Some(hwnd),
            verb,
            &HSTRING::from(target),
            None,
            dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
            SW_SHOWNORMAL,
        )
        .0 as isize
            > 32
    }
}

fn app_action(hwnd: HWND, id: &str, action: AppAction) -> bool {
    let is_file = Path::new(id).is_absolute();
    let target = if is_file {
        HSTRING::from(id)
    } else {
        HSTRING::from(format!("shell:AppsFolder\\{id}"))
    };
    let item: Option<IShellItem> = unsafe { SHCreateItemFromParsingName(&target, None).ok() };
    let verbs: &[&[u8]] = match action {
        AppAction::RunAsAdmin => &[b"runas"],
        AppAction::OpenLocation => &[
            b"openfilelocation",
            b"opencontaining",
            b"openfilelocationmenu",
        ],
        AppAction::Uninstall => &[b"uninstall"],
    };
    if let Some(item) = &item
        && invoke_app_verb(hwnd, item, verbs)
    {
        return true;
    }
    match action {
        AppAction::Uninstall => {
            if !is_file
                && let Some((family, _)) = id.split_once('!')
                && family
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                && open(hwnd, &format!("ms-settings:appsfeatures-app?{family}"))
            {
                return true;
            }
            open(hwnd, "ms-settings:appsfeatures")
        }
        AppAction::RunAsAdmin | AppAction::OpenLocation => {
            let Some(path) = (if is_file && Path::new(id).exists() {
                Some(id.to_owned())
            } else {
                item.as_ref().and_then(app_path)
            }) else {
                return false;
            };
            if matches!(action, AppAction::RunAsAdmin) {
                return execute(hwnd, &path, w!("runas"));
            }
            unsafe {
                let mut item_id = std::ptr::null_mut();
                if SHParseDisplayName(&HSTRING::from(path), None, &mut item_id, 0, None).is_err() {
                    return false;
                }
                let opened = SHOpenFolderAndSelectItems(item_id, None, 0).is_ok();
                CoTaskMemFree(Some(item_id.cast()));
                opened
            }
        }
    }
}

fn app_path(item: &IShellItem) -> Option<String> {
    const TARGET: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25),
        pid: 2,
    };
    unsafe {
        let value = item
            .cast::<IShellItem2>()
            .and_then(|item| item.GetString(&TARGET))
            .or_else(|_| item.GetDisplayName(SIGDN_FILESYSPATH))
            .ok()?;
        let path = value.to_string().ok();
        CoTaskMemFree(Some(value.0.cast()));
        path.filter(|path| Path::new(path).is_file())
    }
}

fn invoke_app_verb(hwnd: HWND, item: &IShellItem, verbs: &[&[u8]]) -> bool {
    unsafe {
        let Ok(context) = item.BindToHandler::<_, IContextMenu>(None, &BHID_SFUIObject) else {
            return false;
        };
        let Ok(menu) = CreatePopupMenu() else {
            return false;
        };
        let entries = context.QueryContextMenu(menu, 0, 1, 0x7fff, CMF_NORMAL | CMF_EXTENDEDVERBS);
        let command = entries
            .is_ok()
            .then(|| {
                (0..(entries.0 as usize & 0xffff)).find(|&id| {
                    let mut name = [0u8; 128];
                    context
                        .GetCommandString(
                            id,
                            GCS_VERBA,
                            None,
                            PSTR(name.as_mut_ptr()),
                            name.len() as u32,
                        )
                        .is_ok()
                        && verbs.iter().any(|verb| {
                            name.split(|&c| c == 0)
                                .next()
                                .is_some_and(|name| name.eq_ignore_ascii_case(verb))
                        })
                })
            })
            .flatten();
        let result = command.is_some_and(|id| {
            context
                .InvokeCommand(&CMINVOKECOMMANDINFO {
                    cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                    hwnd,
                    lpVerb: PCSTR(id as *const u8),
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                })
                .is_ok()
        });
        let _ = DestroyMenu(menu);
        result
    }
}

fn windows_app(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    let family = id.split('!').next().unwrap_or_default();
    family.ends_with("_cw5n1h2txyewy")
        || family.ends_with("_8wekyb3d8bbwe")
            && [
                "microsoft.windows",
                "microsoft.paint_",
                "microsoft.screensketch_",
                "microsoft.microsoftstickynotes_",
                "microsoft.zune",
                "microsoft.todos_",
                "microsoft.gethelp_",
                "microsoft.getstarted_",
                "microsoft.people_",
                "microsoft.bing",
                "microsoft.xbox",
                "microsoft.yourphone_",
                "microsoft.desktopappinstaller_",
                "microsoft.sechealthui_",
                "microsoft.soundrecorder_",
                "microsoft.microsoftsolitairecollection_",
                "microsoft.outlookforwindows_",
                "microsoft.gamingapp_",
                "microsoft.microsoftofficehub_",
                "microsoft.clipchamp_",
                "microsoft.client.",
            ]
            .iter()
            .any(|prefix| family.starts_with(prefix))
        || id.starts_with("microsoft.windows.")
        || id.starts_with("windows.")
        || matches!(
            id.as_str(),
            "microsoft.internetexplorer.default" | "microsoft.microsoftedge.stable" | "msedge"
        )
}

fn prepare(mut apps: Vec<App>) -> Vec<App> {
    apps.retain(|a| !a.id.is_empty() && !a.name.is_empty());
    for a in &mut apps {
        a.key = normalize(&a.name);
        a.builtin |= windows_app(&a.id);
    }
    apps
}
fn scan(config: &data::Config) -> Result<Vec<App>> {
    let mut apps = scan_folder("shell:::{4234d49b-0245-4df3-b780-3893943456e1}", false)?;
    if let Ok(items) = scan_folder(crate::komet::pages::CONTROL, true) {
        apps.extend(items);
    }
    // All Tasks exposes individual Control Panel actions, including system properties.
    if let Ok(tasks) = scan_folder(crate::komet::pages::TASKS, true) {
        let mut names: HashSet<_> = apps.iter().map(|app| normalize(&app.name)).collect();
        apps.extend(
            tasks
                .into_iter()
                .filter(|task| names.insert(normalize(&task.name))),
        );
    }
    let mut seen_names: HashSet<String> = apps.iter().map(|app| normalize(&app.name)).collect();
    let mut seen_paths: HashSet<String> = HashSet::new();
    for (dir, depth, include_exe) in scan_roots(config) {
        scan_directory(
            &dir,
            depth,
            include_exe,
            &mut seen_names,
            &mut seen_paths,
            &mut apps,
        );
    }
    Ok(apps)
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let raw = SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let path = raw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(raw.0.cast()));
        path
    }
}

fn fixed_drives() -> Vec<PathBuf> {
    const DRIVE_FIXED: u32 = 3;
    unsafe {
        let len = GetLogicalDriveStringsW(None);
        if len == 0 {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let written = GetLogicalDriveStringsW(Some(&mut buf));
        if written == 0 {
            return Vec::new();
        }
        buf[..written as usize]
            .split(|&c| c == 0)
            .filter(|slice| !slice.is_empty())
            .filter_map(|slice| {
                let mut z = slice.to_vec();
                z.push(0);
                if GetDriveTypeW(PCWSTR(z.as_ptr())) == DRIVE_FIXED {
                    Some(PathBuf::from(String::from_utf16_lossy(slice)))
                } else {
                    None
                }
            })
            .collect()
    }
}

fn scan_roots(config: &data::Config) -> Vec<(PathBuf, usize, bool)> {
    let mut roots = Vec::new();
    // Shortcuts (.lnk / .url) + direct portable apps (.exe) on Desktop
    for folder in [&FOLDERID_Desktop, &FOLDERID_PublicDesktop] {
        if let Some(dir) = known_folder(folder) {
            roots.push((dir, 2, true));
        }
    }
    // Start Menu shortcuts (.lnk / .url) not already surfaced by AppsFolder
    for folder in [&FOLDERID_StartMenu, &FOLDERID_CommonStartMenu] {
        if let Some(dir) = known_folder(folder) {
            roots.push((dir, 4, false));
        }
    }
    // Portable apps in Downloads and LocalAppData\Programs
    if let Some(dir) = known_folder(&FOLDERID_Downloads) {
        roots.push((dir, 2, true));
    }
    if let Some(dir) = known_folder(&FOLDERID_LocalAppData) {
        roots.push((dir.join("Programs"), 2, true));
    }
    // Common portable app folders under user profile and fixed drive roots
    let portable_names = ["PortableApps", "Portable", "Apps", "Tools"];
    if let Some(profile) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        for name in portable_names {
            roots.push((profile.join(name), 3, true));
        }
    }
    for drive in fixed_drives() {
        for name in portable_names {
            roots.push((drive.join(name), 3, true));
        }
    }
    // User-configured folders from launcher.ini (portablePaths=...) or KOMET_PORTABLE_PATHS
    for path in &config.portable_paths {
        roots.push((path.clone(), 4, true));
    }
    if let Ok(extra) = std::env::var("KOMET_PORTABLE_PATHS") {
        roots.extend(data::parse_paths(&extra).into_iter().map(|p| (p, 4, true)));
    }
    roots
}

fn scan_directory(
    dir: &Path,
    depth: usize,
    include_exe: bool,
    seen_names: &mut HashSet<String>,
    seen_paths: &mut HashSet<String>,
    apps: &mut Vec<App>,
) {
    if depth == 0 || !dir.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if file_type.is_dir() {
            if !skip_dir(file_name) {
                scan_directory(&path, depth - 1, include_exe, seen_names, seen_paths, apps);
            }
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let is_shortcut = ext.eq_ignore_ascii_case("lnk") || ext.eq_ignore_ascii_case("url");
        let is_exe = include_exe && ext.eq_ignore_ascii_case("exe");
        if !is_shortcut && !is_exe {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if stem.is_empty() || (is_exe && is_noise_exe(stem)) {
            continue;
        }
        let key = normalize(stem);
        let full = path.to_string_lossy();
        let path_key = full.to_ascii_lowercase();
        if !seen_paths.insert(path_key) || !seen_names.insert(key) {
            continue;
        }
        apps.push(App {
            builtin: false,
            id: full.into_owned(),
            name: stem.to_owned(),
            key: String::new(),
        });
    }
}

fn skip_dir(name: &str) -> bool {
    name.starts_with('.')
        || name.eq_ignore_ascii_case("Windows")
        || name.eq_ignore_ascii_case("Program Files")
        || name.eq_ignore_ascii_case("Program Files (x86)")
        || name.eq_ignore_ascii_case("node_modules")
        || name.eq_ignore_ascii_case("target")
        || name.eq_ignore_ascii_case("dist")
        || name.eq_ignore_ascii_case("build")
        || name.eq_ignore_ascii_case("out")
        || name.eq_ignore_ascii_case("__pycache__")
        || name.eq_ignore_ascii_case("temp")
        || name.eq_ignore_ascii_case("tmp")
        || name.eq_ignore_ascii_case("$Recycle.Bin")
        || name.eq_ignore_ascii_case("System Volume Information")
}

fn is_noise_exe(stem: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    lower.starts_with("unins")
        || lower.starts_with("setup")
        || lower.starts_with("vcredist")
        || lower.starts_with("vc_redist")
        || lower.starts_with("dxsetup")
        || lower.starts_with("crashpad")
        || lower.starts_with("crashreporter")
        || lower.starts_with("crash_reporter")
        || lower.starts_with("elevate")
        || lower.starts_with("redist")
        || lower.ends_with("uninstall")
        || lower.ends_with("uninstaller")
        || lower.ends_with("updater")
        || lower.ends_with("helper")
}
fn folder_items(folder_name: &str) -> Result<IEnumShellItems> {
    unsafe {
        let folder: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(folder_name), None)?;
        folder.BindToHandler(None, &BHID_EnumItems)
    }
}
fn next_item(items: &IEnumShellItems) -> Result<Option<IShellItem>> {
    let mut slot = [None];
    let mut count = 0;
    unsafe {
        items.Next(&mut slot, Some(&mut count))?;
    }
    Ok(slot[0].take())
}
fn shell_name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    unsafe {
        let value = item.GetDisplayName(kind).ok()?;
        let string = value.to_string().ok();
        CoTaskMemFree(Some(value.0.cast()));
        string
    }
}
fn open_task(hwnd: HWND, id: &str) -> Result<bool> {
    // All Tasks exposes stable IDs, but ShellExecute cannot parse them back into
    // executable items. Resolve the selected ID in the command thread's apartment.
    let Some(target) = id.strip_prefix("shell:") else {
        return Ok(false);
    };
    let items = folder_items(crate::komet::pages::TASKS)?;
    while let Some(item) = next_item(&items)? {
        if shell_name(&item, SIGDN_DESKTOPABSOLUTEPARSING).as_deref() == Some(target) {
            return Ok(invoke_app_verb(hwnd, &item, &[b"open"]));
        }
    }
    Ok(false)
}
fn scan_folder(folder_name: &str, panel: bool) -> Result<Vec<App>> {
    let windows = std::env::var_os("SystemRoot").map(PathBuf::from);
    let items = folder_items(folder_name)?;
    let mut result = Vec::new();
    while let Some(item) = next_item(&items)? {
        if let (Some(id), Some(name)) = (
            shell_name(
                &item,
                if panel {
                    SIGDN_DESKTOPABSOLUTEPARSING
                } else {
                    SIGDN_PARENTRELATIVEPARSING
                },
            ),
            shell_name(&item, SIGDN_NORMALDISPLAY),
        ) {
            let id = if panel {
                let full = format!("shell:{id}");
                if !full.starts_with(crate::komet::pages::CONTROL) {
                    continue;
                }
                full
            } else {
                id
            };
            let builtin = panel
                || windows_app(&id)
                || (!id.contains('!')
                    && app_path(&item).is_some_and(|path| {
                        windows
                            .as_ref()
                            .is_some_and(|root| Path::new(&path).starts_with(root))
                    }));
            result.push(App {
                builtin,
                id,
                name,
                key: String::new(),
            });
        }
    }
    Ok(result)
}
fn cached_icon(root: &Path, id: &str) -> Option<Icon> {
    let mut hash = DefaultHasher::new();
    id.hash(&mut hash);
    let file = root
        .join("icons-rust")
        .join(format!("{:016x}.bgra", hash.finish()));
    if file
        .metadata()
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < Duration::from_secs(86400))
        && let Ok(bytes) = fs::read(&file)
        && bytes.len() == 64 * 64 * 4
    {
        return Some(Icon {
            width: 64,
            height: 64,
            bytes,
        });
    }
    let icon = extract_icon(id).ok()?;
    if icon.width == 64 && icon.height == 64 {
        let _ = fs::create_dir_all(file.parent()?);
        let _ = fs::write(file, &icon.bytes);
    }
    Some(icon)
}
fn extract_icon(id: &str) -> Result<Icon> {
    unsafe {
        let parsing =
            if id.starts_with("ms-settings:") || id.starts_with(crate::komet::pages::TASKS) {
                crate::komet::pages::target(crate::komet::pages::SETTINGS_ICON)
            } else if Path::new(id).is_absolute() {
                id.to_owned()
            } else {
                crate::komet::pages::target(id)
            };
        let path = HSTRING::from(parsing);
        let item: IShellItem = SHCreateItemFromParsingName(&path, None)?;
        let factory: IShellItemImageFactory = item.cast()?;
        let bmp = factory.GetImage(SIZE { cx: 64, cy: 64 }, SIIGBF_ICONONLY)?;
        let mut bm = BITMAP::default();
        GetObjectW(
            bmp.into(),
            std::mem::size_of::<BITMAP>() as i32,
            Some((&mut bm as *mut BITMAP).cast()),
        );
        let mut bytes = vec![0; (bm.bmWidth * bm.bmHeight * 4).max(0) as usize];
        let mut info = BITMAPINFO::default();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: bm.bmWidth,
            biHeight: -bm.bmHeight,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let dc = GetDC(None);
        let count = GetDIBits(
            dc,
            bmp,
            0,
            bm.bmHeight as u32,
            Some(bytes.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        let _ = DeleteObject(bmp.into());
        if count == 0 {
            return Err(windows::core::Error::from_thread());
        }
        // Some Shell providers return an opaque DIB whose reserved alpha byte is zero.
        if bytes.chunks_exact(4).all(|p| p[3] == 0) {
            for p in bytes.chunks_exact_mut(4) {
                p[3] = 255;
            }
        } else {
            for p in bytes.chunks_exact_mut(4) {
                let a = p[3];
                if a == 0 {
                    p[..3].fill(0);
                } else if p[..3].iter().any(|&c| c > a) {
                    for c in &mut p[..3] {
                        *c = (u16::from(*c) * u16::from(a) / 255) as u8;
                    }
                }
            }
        }
        Ok(Icon {
            width: bm.bmWidth as u32,
            height: bm.bmHeight as u32,
            bytes,
        })
    }
}
fn volume(level: Option<f32>, mute: Option<bool>) -> Result<(f32, bool)> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
        let endpoint = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let control: IAudioEndpointVolume = endpoint.Activate(CLSCTX_INPROC_SERVER, None)?;
        if let Some(v) = level {
            control.SetMasterVolumeLevelScalar(v, std::ptr::null())?;
        }
        if let Some(m) = mute {
            control.SetMute(m, std::ptr::null())?;
        }
        Ok((
            control.GetMasterVolumeLevelScalar()?,
            control.GetMute()?.as_bool(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects_windows_apps() {
        assert!(windows_app("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"));
        assert!(!windows_app("Firefox"));
    }
    #[test]
    fn control_panel_items_are_resolvable() -> Result<()> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        let items = scan_folder(crate::komet::pages::CONTROL, true)?;
        assert!(!items.is_empty());
        assert!(items.iter().any(|item| extract_icon(&item.id).is_ok()));
        unsafe {
            CoUninitialize();
        }
        Ok(())
    }
    #[test]
    fn scans_shortcuts_and_portable_apps_with_filtering() -> std::io::Result<()> {
        let root = std::env::temp_dir().join(format!("Komet-scan-{}", std::process::id()));
        let nested = root.join("Everything");
        let ignored = root.join("node_modules");
        fs::create_dir_all(&nested)?;
        fs::create_dir_all(&ignored)?;
        fs::write(root.join("My Shortcut.lnk"), b"")?;
        fs::write(root.join("Docs.url"), b"")?;
        fs::write(nested.join("Everything.exe"), b"")?;
        fs::write(nested.join("unins000.exe"), b"")?;
        fs::write(nested.join("crashpad_handler.exe"), b"")?;
        fs::write(ignored.join("ignored.exe"), b"")?;

        let mut seen_names = HashSet::new();
        let mut seen_paths = HashSet::new();
        let mut apps = Vec::new();
        scan_directory(&root, 3, true, &mut seen_names, &mut seen_paths, &mut apps);
        fs::remove_dir_all(&root)?;

        let names: HashSet<_> = apps.iter().map(|a| a.name.as_str()).collect();
        assert!(names.contains("My Shortcut"));
        assert!(names.contains("Docs"));
        assert!(names.contains("Everything"));
        assert!(!names.contains("unins000"));
        assert!(!names.contains("crashpad_handler"));
        assert!(!names.contains("ignored"));
        Ok(())
    }
}
