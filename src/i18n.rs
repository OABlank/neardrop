#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Ru,
    En,
}

impl Lang {
    pub fn parse(s: &str) -> Self {
        if s.eq_ignore_ascii_case("en") {
            Self::En
        } else {
            Self::Ru
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Ru => "ru",
            Self::En => "en",
        }
    }
}

pub struct Texts {
    pub subtitle: &'static str,
    pub online: &'static str,
    pub offline: &'static str,
    pub no_network: &'static str,
    pub pairing: &'static str,
    pub new_code: &'static str,
    pub copy: &'static str,
    pub copied: &'static str,
    pub address: &'static str,
    pub token: &'static str,
    pub copy_address: &'static str,
    pub copy_token: &'static str,
    pub rotate_token: &'static str,
    pub rotate_confirm: &'static str,
    pub rotate_yes: &'static str,
    pub cancel: &'static str,
    pub recent: &'static str,
    pub no_recent: &'static str,
    pub inbox: &'static str,
    pub browse: &'static str,
    pub open_folder: &'static str,
    pub port: &'static str,
    pub port_hint: &'static str,
    pub startup: &'static str,
    pub shell: &'static str,
    pub firewall: &'static str,
    pub allow_public: &'static str,
    pub windows_only: &'static str,
    pub send_title: &'static str,
    pub scan: &'static str,
    pub waiting: &'static str,
    pub close: &'static str,
    pub wifi: &'static str,
    pub mdns: &'static str,
    pub tray_open: &'static str,
    pub tray_inbox: &'static str,
    pub tray_quit: &'static str,
    pub toast_title: &'static str,
    pub toast_action: &'static str,
    pub menu_send: &'static str,
    pub no_files: &'static str,
    pub overall: &'static str,
    pub link_ttl: &'static str,
    pub security: &'static str,
    pub web_send: &'static str,
    pub web_receive: &'static str,
    pub web_pick: &'static str,
    pub web_send_hint: &'static str,
    pub web_receive_hint: &'static str,
    pub web_empty_receive: &'static str,
    pub web_download: &'static str,
    pub web_download_all: &'static str,
    pub web_pair_title: &'static str,
    pub web_pair_body: &'static str,
    pub web_pair_button: &'static str,
    pub web_bad_code: &'static str,
    pub web_rate: &'static str,
    pub web_expired: &'static str,
    pub web_used: &'static str,
    pub web_failed: &'static str,
    pub web_sent: &'static str,
    pub web_help: &'static str,
    pub web_help_title: &'static str,
    pub web_large: &'static str,
    pub web_shortcut: &'static str,
    pub web_code_ph: &'static str,
    pub steps: &'static [&'static str],
}

pub fn texts(lang: Lang) -> &'static Texts {
    match lang {
        Lang::Ru => &RU,
        Lang::En => &EN,
    }
}

pub fn format_bytes(n: u64, lang: Lang) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let (value, unit) = if n >= (1 << 30) {
        (n as f64 / GB, if lang == Lang::Ru { "ГБ" } else { "GB" })
    } else if n >= (1 << 20) {
        (n as f64 / MB, if lang == Lang::Ru { "МБ" } else { "MB" })
    } else if n >= (1 << 10) {
        (n as f64 / KB, if lang == Lang::Ru { "КБ" } else { "KB" })
    } else if lang == Lang::Ru {
        return format!("{n} Б");
    } else {
        return format!("{n} B");
    };
    let num = if value >= 10.0 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    };
    let num = if lang == Lang::Ru {
        num.replace('.', ",")
    } else {
        num
    };
    format!("{num} {unit}")
}

pub fn received_line(lang: Lang, names: &[String]) -> String {
    match (lang, names.len()) {
        (_, 0) => String::new(),
        (Lang::Ru, 1) => format!("Получен файл {}", names[0]),
        (Lang::En, 1) => format!("Received {}", names[0]),
        (Lang::Ru, n) => format!("Получено файлов: {n}"),
        (Lang::En, n) => format!("Received {n} files"),
    }
}

const RU_STEPS: [&str; 9] = [
    "Откройте приложение «Команды» и создайте команду. Назовите её «Отправить в NearDrop».",
    "Нажмите (i) → включите «Показывать в меню „Поделиться“». Отметьте типы: Изображения, Фильмы, Файлы, PDF.",
    "Добавьте действие «Текст». Вставьте адрес компьютера (кнопка «Копировать адрес» в NearDrop, без слэша в конце). Нажмите имя действия и переименуйте результат в BASE.",
    "Добавьте второе действие «Текст» и вставьте токен (кнопка «Копировать токен»). Переименуйте результат в TOKEN.",
    "Добавьте «Повторить для каждого». В поле «Для каждого» выберите «Ввод команды» (Shortcut Input).",
    "Внутри цикла добавьте «Получить содержимое URL». URL: переменная BASE, сразу за ней допишите текст /api/upload/raw. Метод: POST.",
    "В том же действии откройте «Заголовки». Добавьте X-NearDrop-Token и подставьте переменную TOKEN. Добавьте X-Filename и подставьте «Элемент повтора», затем нажмите на него и выберите свойство «Имя».",
    "Тело запроса: «Файл». В поле файла выберите «Элемент повтора». После цикла добавьте «Показать уведомление»: заголовок NearDrop, текст «Отправлено на компьютер».",
    "Ссылка iCloud: кнопка «Поделиться» у готовой команды → «Скопировать ссылку iCloud». Ссылку подписывает ваш Apple ID. NearDrop не может создать её сам — Apple не подписывает чужие файлы. Файл .shortcut в папке shortcuts — черновик без подписи; на новых iOS надёжнее собрать команду по этим шагам.",
];

const EN_STEPS: [&str; 9] = [
    "Open Shortcuts and create a shortcut named “Send to NearDrop”.",
    "Tap the (i) button, turn on “Show in Share Sheet”, and accept Images, Media, Files, and PDFs.",
    "Add a Text action. Paste the computer address from NearDrop (“Copy address”, no trailing slash). Rename that action’s result to BASE.",
    "Add a second Text action with the token (“Copy token”). Rename its result to TOKEN.",
    "Add “Repeat with Each”. Set the input to Shortcut Input.",
    "Inside the loop add “Get Contents of URL”. URL: the BASE variable immediately followed by the text /api/upload/raw. Method: POST.",
    "Open Headers. Add X-NearDrop-Token and insert the TOKEN variable. Add X-Filename, insert Repeat Item, then tap it and choose the Name property.",
    "Request Body: File. Set the file to Repeat Item. After the loop add Show Notification: title NearDrop, body “Sent to computer”.",
    "iCloud link: on the finished shortcut tap Share → Copy iCloud Link. Your Apple ID signs that link. NearDrop cannot mint it. The .shortcut file in the shortcuts folder is an unsigned draft; on current iOS, building the shortcut by hand is the reliable path.",
];

static RU: Texts = Texts {
    subtitle: "Обмен файлами с iPhone",
    online: "В сети",
    offline: "Сервер не запущен",
    no_network: "Нет адреса в локальной сети. iPhone не сможет подключиться.",
    pairing: "Код сопряжения",
    new_code: "Новый код",
    copy: "Копировать",
    copied: "Скопировано",
    address: "Адрес",
    token: "Токен",
    copy_address: "Копировать адрес",
    copy_token: "Копировать токен",
    rotate_token: "Сменить токен",
    rotate_confirm: "Старый токен перестанет работать. Обновите команду на iPhone.",
    rotate_yes: "Сменить",
    cancel: "Отмена",
    recent: "Недавние",
    no_recent: "Пока пусто",
    inbox: "Папка приёма",
    browse: "Обзор",
    open_folder: "Открыть папку",
    port: "Порт",
    port_hint: "Новый порт применится после перезапуска",
    startup: "Запускать вместе с Windows",
    shell: "Пункт «Отправить на iPhone» в Проводнике",
    firewall: "Разрешить в брандмауэре",
    allow_public: "Принимать клиентов не из локальной сети",
    windows_only: "Это действие есть в сборке для Windows",
    send_title: "Отправить на iPhone",
    scan: "Отсканируйте код камерой iPhone",
    waiting: "Ожидание",
    close: "Закрыть",
    wifi: "iPhone и компьютер должны быть в одной сети Wi-Fi",
    mdns: "Имя в сети",
    tray_open: "Открыть NearDrop",
    tray_inbox: "Открыть папку",
    tray_quit: "Выход",
    toast_title: "NearDrop",
    toast_action: "Открыть папку",
    menu_send: "Отправить на iPhone",
    no_files: "Нет файлов",
    overall: "Всего",
    link_ttl: "Ссылка действует 30 минут",
    security: "Доступ",
    web_send: "На компьютер",
    web_receive: "С компьютера",
    web_pick: "Выбрать фото или файлы",
    web_send_hint: "Файлы сохраняются в папку «From iPhone» на компьютере.",
    web_receive_hint: "Файлы, которые вы отправили из Проводника.",
    web_empty_receive: "На компьютере выберите файлы и нажмите «Отправить на iPhone».",
    web_download: "Скачать",
    web_download_all: "Скачать всё",
    web_pair_title: "Подключить iPhone",
    web_pair_body: "Введите код с экрана NearDrop на компьютере.",
    web_pair_button: "Подключить",
    web_bad_code: "Неверный код",
    web_rate: "Слишком много попыток. Подождите минуту.",
    web_expired: "Код истёк. Нажмите «Новый код» на компьютере.",
    web_used: "Этот код уже использован. Создайте новый на компьютере.",
    web_failed: "Не отправлено",
    web_sent: "Отправлено",
    web_help: "Команда для меню «Поделиться»",
    web_help_title: "Команда «Команды»",
    web_large: "Большие файлы скачивает Safari. Полоска на этой странице и окно на компьютере показывают прогресс.",
    web_shortcut: "Адрес и токен для команды",
    web_code_ph: "XXXX-XXXX",
    steps: &RU_STEPS,
};

static EN: Texts = Texts {
    subtitle: "File exchange with iPhone",
    online: "Online",
    offline: "Server is not running",
    no_network: "No LAN address. The iPhone will not be able to connect.",
    pairing: "Pairing code",
    new_code: "New code",
    copy: "Copy",
    copied: "Copied",
    address: "Address",
    token: "Token",
    copy_address: "Copy address",
    copy_token: "Copy token",
    rotate_token: "Rotate token",
    rotate_confirm: "The old token will stop working. Update the shortcut on the iPhone.",
    rotate_yes: "Rotate",
    cancel: "Cancel",
    recent: "Recent",
    no_recent: "Nothing yet",
    inbox: "Inbox folder",
    browse: "Browse",
    open_folder: "Open folder",
    port: "Port",
    port_hint: "A new port applies after restart",
    startup: "Start with Windows",
    shell: "“Send to iPhone” in File Explorer",
    firewall: "Allow in the firewall",
    allow_public: "Accept clients from outside the local network",
    windows_only: "This action is available in the Windows build",
    send_title: "Send to iPhone",
    scan: "Scan this code with the iPhone camera",
    waiting: "Waiting",
    close: "Close",
    wifi: "The iPhone and the PC need to be on the same Wi-Fi",
    mdns: "Network name",
    tray_open: "Open NearDrop",
    tray_inbox: "Open folder",
    tray_quit: "Quit",
    toast_title: "NearDrop",
    toast_action: "Open folder",
    menu_send: "Send to iPhone",
    no_files: "No files",
    overall: "Total",
    link_ttl: "This link works for 30 minutes",
    security: "Access",
    web_send: "To computer",
    web_receive: "From computer",
    web_pick: "Choose photos or files",
    web_send_hint: "Files are saved to the “From iPhone” folder on the computer.",
    web_receive_hint: "Files you sent from File Explorer.",
    web_empty_receive: "On the computer, select files and choose “Send to iPhone”.",
    web_download: "Download",
    web_download_all: "Download all",
    web_pair_title: "Connect iPhone",
    web_pair_body: "Enter the code shown in NearDrop on the computer.",
    web_pair_button: "Connect",
    web_bad_code: "Wrong code",
    web_rate: "Too many attempts. Wait a minute.",
    web_expired: "The code expired. Tap “New code” on the computer.",
    web_used: "This code was already used. Create a new one on the computer.",
    web_failed: "Not sent",
    web_sent: "Sent",
    web_help: "Share Sheet shortcut",
    web_help_title: "Shortcuts recipe",
    web_large: "Safari downloads large files. The bar on this page and the window on the computer show progress.",
    web_shortcut: "Address and token for the shortcut",
    web_code_ph: "XXXX-XXXX",
    steps: &EN_STEPS,
};
