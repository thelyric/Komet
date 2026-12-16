use crate::komet::data::{App, normalize};

pub const CONTROL: &str = r"shell:::{26EE0668-A00A-44D7-9371-BEB064C98683}\0";
pub const TASKS: &str =
    r"shell:::{26EE0668-A00A-44D7-9371-BEB064C98683}\0\::{ED7BA470-8E54-465E-825C-99712043E01C}";
const SYSTEM_ENV: &str = "{E2394C16-F45A-496F-83CC-49E163281662}";
pub const SETTINGS_ICON: &str =
    "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";

// Keep launch targets independent of user text and of translated labels.
const SETTINGS: &[(&str, [&str; 3])] = &[
    ("display", ["Display", "Pantalla", "Màn hình"]),
    (
        "nightlight",
        ["Night light", "Luz nocturna", "Ánh sáng đêm"],
    ),
    (
        "display-advanced",
        ["Advanced display", "Pantalla avanzada", "Màn hình nâng cao"],
    ),
    (
        "display-advancedgraphics",
        ["Graphics", "Gráficos", "Đồ họa"],
    ),
    ("sound", ["Sound", "Sonido", "Âm thanh"]),
    (
        "apps-volume",
        ["Volume mixer", "Mezclador de volumen", "Bộ trộn âm lượng"],
    ),
    (
        "notifications",
        ["Notifications", "Notificaciones", "Thông báo"],
    ),
    (
        "powersleep",
        [
            "Power and sleep",
            "Energía y suspensión",
            "Nguồn và chế độ ngủ",
        ],
    ),
    (
        "storagesense",
        ["Storage", "Almacenamiento", "Dung lượng lưu trữ"],
    ),
    ("clipboard", ["Clipboard", "Portapapeles", "Bảng tạm"]),
    (
        "about",
        [
            "About this PC",
            "Acerca de este equipo",
            "Giới thiệu máy tính",
        ],
    ),
    ("bluetooth", ["Bluetooth", "Bluetooth", "Bluetooth"]),
    (
        "printers",
        [
            "Printers and scanners",
            "Impresoras y escáneres",
            "Máy in và máy quét",
        ],
    ),
    ("mousetouchpad", ["Mouse", "Mouse", "Chuột"]),
    (
        "devices-touchpad",
        ["Touchpad", "Panel táctil", "Bàn di chuột"],
    ),
    (
        "network",
        ["Network and Internet", "Red e Internet", "Mạng và Internet"],
    ),
    ("network-wifi", ["Wi-Fi", "Wi-Fi", "Wi-Fi"]),
    ("network-ethernet", ["Ethernet", "Ethernet", "Ethernet"]),
    ("network-vpn", ["VPN", "VPN", "VPN"]),
    ("network-proxy", ["Proxy", "Proxy", "Proxy"]),
    (
        "network-mobilehotspot",
        [
            "Mobile hotspot",
            "Zona con cobertura móvil",
            "Điểm truy cập di động",
        ],
    ),
    (
        "personalization",
        ["Personalization", "Personalización", "Cá nhân hóa"],
    ),
    (
        "personalization-background",
        ["Background", "Fondo", "Hình nền"],
    ),
    ("colors", ["Colors", "Colores", "Màu sắc"]),
    ("themes", ["Themes", "Temas", "Chủ đề"]),
    (
        "lockscreen",
        ["Lock screen", "Pantalla de bloqueo", "Màn hình khóa"],
    ),
    ("taskbar", ["Taskbar", "Barra de tareas", "Thanh tác vụ"]),
    (
        "personalization-start",
        ["Start menu", "Menú Inicio", "Menu Bắt đầu"],
    ),
    ("fonts", ["Fonts", "Fuentes", "Phông chữ"]),
    (
        "appsfeatures",
        [
            "Installed apps",
            "Aplicaciones instaladas",
            "Ứng dụng đã cài đặt",
        ],
    ),
    (
        "defaultapps",
        [
            "Default apps",
            "Aplicaciones predeterminadas",
            "Ứng dụng mặc định",
        ],
    ),
    (
        "startupapps",
        [
            "Startup apps",
            "Aplicaciones de inicio",
            "Ứng dụng khởi động",
        ],
    ),
    ("yourinfo", ["Accounts", "Cuentas", "Tài khoản"]),
    (
        "signinoptions",
        [
            "Sign-in options",
            "Opciones de inicio de sesión",
            "Tùy chọn đăng nhập",
        ],
    ),
    (
        "dateandtime",
        ["Date and time", "Fecha y hora", "Ngày và giờ"],
    ),
    (
        "regionlanguage",
        [
            "Language and region",
            "Idioma y región",
            "Ngôn ngữ và khu vực",
        ],
    ),
    (
        "gaming-gamemode",
        ["Game Mode", "Modo de juego", "Chế độ trò chơi"],
    ),
    ("easeofaccess-keyboard", ["Keyboard", "Teclado", "Bàn phím"]),
    ("privacy", ["Privacy", "Privacidad", "Quyền riêng tư"]),
    ("privacy-webcam", ["Camera", "Cámara", "Camera"]),
    ("privacy-microphone", ["Microphone", "Micrófono", "Micrô"]),
    (
        "windowsdefender",
        [
            "Windows Security",
            "Seguridad de Windows",
            "Bảo mật Windows",
        ],
    ),
    (
        "windowsupdate",
        ["Windows Update", "Windows Update", "Windows Update"],
    ),
    (
        "windowsupdate-history",
        [
            "Update history",
            "Historial de actualizaciones",
            "Lịch sử cập nhật",
        ],
    ),
    ("recovery", ["Recovery", "Recuperación", "Khôi phục"]),
    ("activation", ["Activation", "Activación", "Kích hoạt"]),
];

pub fn append(apps: &mut Vec<App>, language: usize) {
    let settings = ["Settings", "Configuración", "Cài đặt"][language];
    let panel = ["Control Panel", "Panel de control", "Bảng điều khiển"][language];
    // Keep this task available during the first Shell scan and on older cached indexes.
    let env_id = format!(r"{TASKS}\{SYSTEM_ENV}");
    let env_labels = [
        "Edit the system environment variables",
        "Editar las variables de entorno del sistema",
        "Chỉnh sửa biến môi trường hệ thống",
    ];
    if !apps.iter().any(|app| app.id == env_id) {
        apps.push(App {
            id: env_id.clone(),
            name: env_labels[language].into(),
            key: normalize(env_labels[language]),
            builtin: true,
        });
    }
    for app in apps.iter_mut().filter(|a| a.id.starts_with(CONTROL)) {
        if app.id == env_id {
            app.name = env_labels[language].into();
            for label in env_labels {
                app.key.push('|');
                app.key.push_str(&normalize(label));
            }
            app.key.push_str(
                "|environment variables|system environment variables|env vars|path|bien moi truong",
            );
        }
        app.name = format!("{} · {panel}", app.name);
    }
    if !apps
        .iter()
        .any(|a| a.id.eq_ignore_ascii_case(SETTINGS_ICON))
    {
        apps.push(App {
            id: "ms-settings:".into(),
            name: settings.into(),
            key: format!("{}|settings|windows settings", normalize(settings)),
            builtin: true,
        });
    }
    let panel_key = normalize(panel);
    if !apps
        .iter()
        .any(|a| a.key == "control panel" || a.key == panel_key)
    {
        apps.push(App {
            id: CONTROL.into(),
            name: panel.into(),
            key: format!("{}|control panel", normalize(panel)),
            builtin: true,
        });
    }
    for &(uri, labels) in SETTINGS {
        let name = format!("{} · {settings}", labels[language]);
        let mut key = labels.map(normalize).join("|");
        if uri == "network-wifi" {
            key.push_str("|wifi");
        }
        apps.push(App {
            id: format!("ms-settings:{uri}"),
            name,
            key,
            builtin: true,
        });
    }
}

pub fn target(id: &str) -> String {
    if std::path::Path::new(id).is_absolute()
        || id == "ms-settings:"
        || id
            .strip_prefix("ms-settings:")
            .is_some_and(|uri| SETTINGS.iter().any(|x| x.0 == uri))
        || id == CONTROL
        || id
            .strip_prefix(CONTROL)
            .is_some_and(|tail| tail.starts_with('\\'))
    {
        id.to_owned()
    } else {
        format!("shell:AppsFolder\\{id}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_absolute_paths_as_direct_targets() {
        assert_eq!(
            target(r"C:\Users\Test\Desktop\Tool.lnk"),
            r"C:\Users\Test\Desktop\Tool.lnk"
        );
        assert_eq!(
            target(r"D:\Portable\App\App.exe"),
            r"D:\Portable\App\App.exe"
        );
        assert_eq!(
            target("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"),
            r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"
        );
    }
}
