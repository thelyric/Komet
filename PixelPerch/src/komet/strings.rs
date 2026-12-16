// UI resources are stored in English, Spanish, and Vietnamese order.
pub type Text = [&'static str; 3];

pub const COLOR_THEME: Text = ["Color theme", "Tema de color", "Chủ đề màu"];
pub const SYSTEM_THEME: Text = ["System", "Sistema", "Theo Windows"];
pub const LIGHT_THEME: Text = ["Light", "Claro", "Sáng"];
pub const DARK_THEME: Text = ["Dark", "Oscuro", "Tối"];
pub const GRAPHITE: Text = ["Graphite", "Grafito", "Than chì"];
pub const PORCELAIN: Text = ["Porcelain", "Porcelana", "Sứ trắng"];
pub const LINEN: Text = ["Linen", "Lino", "Vải lanh"];
pub const PIXEL: Text = ["Pixel", "Pixel", "Pixel"];
pub const MATERIAL_UI: Text = ["Material UI"; 3];
pub const CODER: Text = ["Coder"; 3];
pub const GAY_MODE: Text = ["Gay Mode"; 3];
pub const APP_DETAILS: Text = ["App details", "Detalles de la app", "Chi tiết ứng dụng"];
pub const ADMIN_SHORT: Text = ["Run as admin", "Como administrador", "Chạy quản trị"];
pub const LOCATION_SHORT: Text = ["File location", "Ubicación", "Vị trí tệp"];
pub const RUN_ADMIN: Text = [
    "Run as administrator",
    "Ejecutar como administrador",
    "Chạy với quyền quản trị",
];
pub const OPEN_LOCATION: Text = [
    "Open file location",
    "Abrir ubicación del archivo",
    "Mở vị trí tệp",
];
pub const UNINSTALL: Text = ["Uninstall…", "Desinstalar…", "Gỡ cài đặt…"];
pub const APP_ACTION_ERROR: Text = [
    "Windows could not perform this action for the app.",
    "Windows no pudo realizar esta acción para la aplicación.",
    "Windows không thực hiện được thao tác này cho ứng dụng.",
];

pub const SEARCH: Text = ["Search applications", "Buscar aplicaciones", "Tìm ứng dụng"];
pub const APPEARANCE: Text = ["Appearance", "Apariencia", "Giao diện"];
pub const VOLUME: Text = ["Volume", "Volumen", "Âm lượng"];
pub const POWER: Text = ["Power", "Energía", "Nguồn"];
pub const LOCK: Text = ["Lock", "Bloquear", "Khóa máy"];
pub const RESTART: Text = ["Restart", "Reiniciar", "Khởi động lại"];
pub const SHUTDOWN: Text = ["Shut down", "Apagar", "Tắt máy"];
pub const CANCEL: Text = ["Cancel", "Cancelar", "Hủy"];
pub const GLASS: Text = ["Glassmorphism", "Cristal translúcido", "Kính trong mờ"];
pub const WIDTH: Text = ["Width", "Ancho", "Chiều rộng"];
pub const INPUT_SIZE: Text = [
    "Search height",
    "Altura de búsqueda",
    "Chiều cao ô tìm kiếm",
];
pub const RADIUS: Text = ["Roundness", "Redondez", "Độ bo góc"];
pub const OPACITY: Text = ["Tint opacity", "Opacidad del tinte", "Độ đục lớp màu"];
pub const BLUR: Text = ["Backdrop blur", "Desenfoque del fondo", "Độ nhòe nền"];
pub const RIM: Text = ["Edge highlight", "Brillo del borde", "Độ sáng viền"];
pub const METEORS: Text = ["Border meteors", "Meteoros del borde", "Sao băng trên viền"];
pub const METEOR_SPEED: Text = ["Meteor speed", "Velocidad de meteoros", "Tốc độ sao băng"];
pub const METEOR_DURATION: Text = [
    "Meteor duration",
    "Duración de meteoros",
    "Thời lượng sao băng",
];
pub const SHOW_CLOCK: Text = ["Show clock", "Mostrar reloj", "Hiện đồng hồ"];
pub const AUTOSTART: Text = [
    "Start with Windows",
    "Iniciar con Windows",
    "Khởi động cùng Windows",
];
pub const AUTOSTART_ERROR: Text = [
    "Windows could not update the sign-in startup entry.",
    "Windows no pudo actualizar el inicio de sesión automático de Komet.",
    "Windows không thể cập nhật mục tự khởi động của Komet khi đăng nhập.",
];
pub const ADMIN_ACCOUNT_REQUIRED: Text = [
    "Administrator mode requires your Windows account to have administrator rights.",
    "El modo administrador requiere que tu cuenta de Windows tenga permisos de administrador.",
    "Chế độ quản trị yêu cầu tài khoản Windows của bạn có quyền quản trị.",
];
pub const ADMIN: Text = [
    "Run as administrator",
    "Ejecutar como administrador",
    "Chạy với quyền quản trị",
];
pub const MUTE: Text = ["Mute", "Silenciar", "Tắt tiếng"];
pub const UNMUTE: Text = ["Unmute", "Reactivar sonido", "Bật tiếng"];
pub const SYSTEM_SOUNDS: Text = ["System sounds", "Sonidos del sistema", "Âm thanh hệ thống"];
pub const AUDIO_PROCESS: Text = ["Audio process", "Proceso de audio", "Tiến trình âm thanh"];
pub const NO_APP_AUDIO: Text = [
    "No apps are playing audio",
    "Ninguna aplicación está reproduciendo audio",
    "Không có ứng dụng nào đang phát âm thanh",
];

pub const OPEN: Text = ["Open Komet", "Abrir Komet", "Mở Komet"];
pub const QUIT: Text = ["Quit Komet", "Salir de Komet", "Thoát Komet"];
pub const CLOSE: Text = ["Close", "Cerrar", "Đóng"];
pub const ACTIVATE: Text = ["Activate", "Activar", "Kích hoạt"];
pub const CLOSE_POWER: Text = [
    "Close power controls",
    "Cerrar controles de energía",
    "Đóng menu nguồn",
];
pub const WEB_SEARCH: Text = ["Search on Google", "Buscar en Google", "Tìm trên Google"];

pub const START_ERROR: Text = [
    "Komet could not start.",
    "No se pudo iniciar Komet.",
    "Không thể khởi động Komet.",
];
pub const SHORTCUT_UNAVAILABLE: Text = [
    "The shortcut is unavailable.",
    "El atajo no está disponible.",
    "Phím tắt không khả dụng.",
];
pub const WIN_UNAVAILABLE: Text = [
    "Windows-key activation is unavailable.",
    "El atajo de la tecla Windows no está disponible.",
    "Phím Windows không khả dụng.",
];
pub const LAUNCH_ERROR: Text = [
    "Windows could not open this application.",
    "Windows no pudo abrir la aplicación.",
    "Windows không mở được ứng dụng này.",
];
pub const SAVE_ERROR: Text = [
    "Could not save appearance.",
    "No se pudo guardar la apariencia.",
    "Không thể lưu giao diện.",
];
pub const POWER_ERROR: Text = [
    "Windows could not start the power action.",
    "Windows no pudo iniciar la acción de energía.",
    "Windows không thực hiện được thao tác nguồn.",
];
pub const GRAPHICS_ERROR: Text = [
    "Could not initialize graphics.",
    "Error al iniciar gráficos.",
    "Không khởi tạo được đồ họa.",
];
