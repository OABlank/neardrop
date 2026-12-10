# NearDrop

Файлы между проводником Windows и iPhone по обычной сети Wi-Fi. На iPhone ничего устанавливать не нужно.

Files between Windows File Explorer and an iPhone over ordinary Wi-Fi. Nothing is installed on the iPhone.

Real AirDrop uses Apple Wireless Direct Link. That protocol is not available on Windows, and this program does not try to speak it. The iPhone uses Safari and, if you want the Share sheet, the built-in Shortcuts app.

---

## English

### What you get

- A Windows tray program. It serves a small website on your LAN and shows a QR code.
- Safari on the iPhone, opened from that QR code. From the page you send photos and files to the PC, and you download files the PC is offering.
- An optional Shortcut in the iPhone Share sheet, so Photos and Files can send the selection straight to the PC.
- In Explorer: **Send to iPhone** on the right-click menu and in **Send to**. It queues the selected files and opens a QR code. The iPhone scans it and downloads them, with progress on both sides.

Received files go to `Downloads\From iPhone`. You can change the folder in the window.

### Why HTTP, not HTTPS

The phone has no NearDrop app and no extra certificate.

- A public certificate cannot be issued for `192.168.x.x` or `something.local`.
- A private certificate is rejected by Safari and by Shortcuts until you install a configuration profile. That is a worse experience than a normal LAN page, and iOS warns heavily about custom certificate authorities.
- The protection is a pairing secret, not TLS. The QR code contains a 256-bit device token. Each “send to iPhone” transfer has its own key, which only unlocks that transfer. Uploads without the token are rejected. Pairing codes are 8 characters from a 32-symbol alphabet, expire after 10 minutes, work once, and lock out after five wrong tries.
- The server also refuses clients whose address is not a local-network address (private, link-local, or carrier-grade NAT), so an accidental port forward does not become a public drop box. There is a checkbox if your LAN really uses public addresses. Leave it off.

Traffic is visible to other devices on the same Wi-Fi. Do not put the token in a screenshot you share, and do not forward the port.

### PC

1. Run `neardrop.exe`. The first time Windows Defender Firewall asks, allow it on **private** networks only. Or use **Allow in the firewall** in the window (that button asks for administrator approval and adds a private-network rule).
2. The window shows a QR code, a pairing code, the address (`http://192.168.x.x:47921`), and a token. Copy the address and the token if you are building the Shortcut.
3. Closing the window leaves the program in the tray. **Quit** in the tray menu exits.
4. Optional: **Start with Windows**, and the Explorer entry. The Explorer entry is registered for the current user, without an administrator account.

On Windows 11 the right-click entry is on the classic menu (Shift+right-click, or **Show more options**). **Send to → Send to iPhone** (or **Отправить на iPhone**) receives every selected file in one go. If Explorer starts the program once per file, NearDrop waits a fraction of a second and opens a single QR code for the whole batch.

The program also advertises `_neardrop._tcp` as `<computer>.local` through mDNS. iOS often resolves that name. If it does not, use the IP address. The IP is what the QR code uses, so a scan keeps working when the name does not.

Default port is **47921**. A busy port moves to the next free one; the window shows the real address. A saved port change applies after restart.

### iPhone, Safari only

1. iPhone and PC on the same Wi-Fi. Not a guest network that isolates clients, and not cellular.
2. Open the camera and scan the QR code in the NearDrop window.
3. Safari asks for the pairing code the first time, unless the QR already included the token (the main window QR does).
4. **To computer**: pick photos or files. The bar is the upload. Large files are streamed; they are not loaded entirely into memory on the PC.
5. **From computer**: this list is filled when you use **Send to iPhone** on the PC. **Download** opens the file in Safari. **Download all** is a zip. Safari’s own download UI handles big files. The page and the PC window both show how many bytes have been sent.

The transfer link lasts 30 minutes from the last use.

### iPhone, Share sheet

The reliable way is to build the shortcut yourself. Apple only signs an iCloud link that your own Apple ID creates. This project cannot mint that link.

`shortcuts/Send-to-NearDrop.shortcut` is an **unsigned** draft generated from `Send-to-NearDrop.plist`. Current iOS usually refuses unsigned shortcuts that arrive from the internet. If the file imports, replace the two Text actions with your address and token. If it does not import, use the steps. They are the same steps shown on the phone page under the copy buttons.

`shortcuts/send-to-neardrop.recipe.json` is the same recipe in a compact form, for anyone who wants to turn a working shortcut into an iCloud link: open the finished shortcut, tap **Share → Copy iCloud Link**.

**Shortcuts (English names, Russian names in parentheses):**

1. New shortcut, name it **Send to NearDrop** (**Отправить в NearDrop**).
2. Tap the (i) button. Turn on **Show in Share Sheet** (**Показывать в меню «Поделиться»**). Accept images, media, files, and PDFs.
3. Add **Text** (**Текст**). Paste the address from NearDrop, with no slash at the end. Rename that result to `BASE`.
4. Add another **Text** with the token. Rename that result to `TOKEN`.
5. Add **Repeat with Each** (**Повторить для каждого**) over **Shortcut Input** (**Ввод команды**).
6. Inside the loop, add **Get Contents of URL** (**Получить содержимое URL**).
   - URL: the `BASE` variable immediately followed by `/api/upload/raw`
   - Method: POST
   - Headers: `X-NearDrop-Token` = `TOKEN`, and `X-Filename` = **Repeat Item → Name** (**Элемент повтора → Имя**)
   - Request Body: **File**. The file is **Repeat Item**.
7. After the loop, add **Show Notification**: title `NearDrop`, body `Sent to computer`.

If the name header is awkward to set, skip it. The PC then saves `file-<time>.jpg` (or another extension from the content type). The bytes are still the photo.

If the IP address changes, edit `BASE`. You can try `http://YOUR-PC.local:47921` when the iPhone resolves the mDNS name shown in the window.

### Security

- The token is the password. It lives in `%APPDATA%\NearDrop\config.json` (mode 0600 on Unix). **Rotate token** invalidates old shortcuts and Safari cookies.
- Filenames from the phone are reduced to a single safe name. Paths like `..\..\evil.exe` cannot leave the inbox. Windows device names (`CON`, `COM1`, …) are renamed.
- Files are written to a partial name and renamed only after the upload finishes. Nothing is executed.
- Downloads only serve files you explicitly queued. There is no “read any path” API.
- Local control (the second Explorer process handing paths to the running one) accepts only `127.0.0.1` and a per-process secret.
- Tokens are compared in constant time. They are not written to the log.

### Build

Requirements: a recent stable Rust. The Windows build is a single exe. It links Windows system libraries (including `msvcrt` for the MinGW build). It does not need the Visual C++ redistributable, WebView2, or a separate runtime.

```bash
cargo test
cargo build --release --target x86_64-pc-windows-msvc
```

From Linux, the same sources cross-compile:

```bash
rustup target add x86_64-pc-windows-gnu
sudo apt install gcc-mingw-w64-x86-64
cargo build --release --target x86_64-pc-windows-gnu
```

`.cargo/config.toml` turns on the static CRT for MSVC and static libgcc for MinGW so the exe is portable.

GitHub Actions (`.github/workflows/ci.yml`) runs the tests on Ubuntu and, on `windows-latest`, the tests plus a release exe, a zip, and an Inno Setup installer (`packaging/neardrop.iss`). The installer is per-user and does not require an administrator account. The firewall rule stays a separate elevated action.

The UI is Russian by default. **EN** in the title bar switches to English. The phone page has the same switch.

Noto Sans (Latin and Cyrillic subset) is embedded for the window. It is under the SIL Open Font License, `assets/fonts/OFL.txt`.

---

## Русский

### Что это

- Программа в трее Windows. Она открывает небольшую страницу в локальной сети и показывает QR-код.
- Safari на iPhone по этому коду. Со страницы можно отправить фото и файлы на компьютер и скачать то, чем компьютер делится.
- Необязательная команда в меню «Поделиться», чтобы «Фото» и «Файлы» отправляли выбранное сразу на компьютер.
- В проводнике: **Отправить на iPhone** в контекстном меню и в **Отправить**. Файлы встают в очередь, открывается QR-код. iPhone сканирует его и скачивает файлы. Прогресс виден и там, и там.

Принятые файлы попадают в `Downloads\From iPhone`. Папку можно сменить в окне.

### Почему HTTP, а не HTTPS

На телефоне нет приложения NearDrop и нет отдельного сертификата.

- Публичный сертификат нельзя выпустить на `192.168.x.x` или `имя.local`.
- Свой сертификат Safari и «Команды» не примут, пока на iPhone не установлен профиль. Это хуже обычной страницы в локальной сети, а iOS серьёзно предупреждает о своих центрах сертификации.
- Защита — секрет сопряжения, не TLS. В QR-коде токен устройства на 256 бит. У каждой передачи «на iPhone» свой ключ, он открывает только её. Без токена загрузка отклоняется. Код сопряжения — 8 символов из алфавита в 32 знака, живёт 10 минут, срабатывает один раз и после пяти ошибок блокируется на минуту.
- Сервер не отвечает клиентам с публичным адресом (разрешены частные сети, link-local и CGNAT). Случайный проброс порта не превращается в открытую приёмку. Если в вашей сети и правда публичные адреса, есть отдельный флажок. По умолчанию он выключен.

Трафик виден другим устройствам в том же Wi-Fi. Не публикуйте токен и не пробрасывайте порт.

### Компьютер

1. Запустите `neardrop.exe`. Когда брандмауэр Windows спросит в первый раз, разрешите программу только в **частных** сетях. Либо нажмите в окне **Разрешить в брандмауэре**: появится запрос администратора и добавится правило для частного профиля.
2. В окне QR-код, код сопряжения, адрес (`http://192.168.x.x:47921`) и токен. Адрес и токен нужны для команды на iPhone.
3. Крестик прячет окно в трей. Выход — пункт **Выход** в меню трея.
4. По желанию: **Запускать вместе с Windows** и пункт проводника. Запись в проводнике делается для текущего пользователя, без прав администратора.

В Windows 11 пункт контекстного меню находится в классическом меню (Shift+правый клик или **Показать дополнительные параметры**). **Отправить → Отправить на iPhone** передаёт все выделенные файлы сразу. Если проводник запускает программу по разу на файл, NearDrop чуть ждёт и открывает один QR-код на всю пачку.

Программа также объявляет службу `_neardrop._tcp` с именем `<компьютер>.local` через mDNS. iOS часто понимает такое имя. Если нет — используйте IP. Именно IP зашит в QR-код, поэтому сканирование работает и без имени.

Порт по умолчанию — **47921**. Если он занят, берётся следующий свободный; в окне виден фактический адрес. Смена сохранённого порта применяется после перезапуска.

### iPhone, только Safari

1. iPhone и компьютер в одной сети Wi-Fi. Не гостевая сеть с изоляцией клиентов и не мобильный интернет.
2. Откройте камеру и наведите на QR-код в окне NearDrop.
3. В первый раз Safari спросит код сопряжения, если только QR уже не содержал токен (QR главного окна его содержит).
4. **На компьютер**: выберите фото или файлы. Полоска — это отправка. Большие файлы идут потоком и не читаются на компьютере целиком в память.
5. **С компьютера**: список появляется, когда на компьютере выбрано **Отправить на iPhone**. **Скачать** открывает файл в Safari. **Скачать всё** — это zip. Крупные файлы забирает сама загрузка Safari. Страница и окно на компьютере показывают, сколько байт уже ушло.

Ссылка на передачу живёт 30 минут с последнего обращения.

### iPhone, меню «Поделиться»

Надёжный путь — собрать команду руками. Apple подписывает ссылку iCloud только от вашего Apple ID. Этот проект такую ссылку создать не может.

`shortcuts/Send-to-NearDrop.shortcut` — **неподписанный** черновик из `Send-to-NearDrop.plist`. Современная iOS обычно не принимает неподписанные команды из интернета. Если файл всё же открылся, замените два действия «Текст» на свой адрес и токен. Если не открылся — соберите команду по шагам. Те же шаги есть на странице телефона под кнопками копирования.

`shortcuts/send-to-neardrop.recipe.json` — та же схема в коротком виде. Когда команда заработает: **Поделиться → Скопировать ссылку iCloud**.

**В приложении «Команды»:**

1. Новая команда, имя **Отправить в NearDrop**.
2. Кнопка (i). Включите **Показывать в меню «Поделиться»**. Типы: изображения, фильмы, файлы, PDF.
3. Действие **Текст**. Вставьте адрес из NearDrop без слэша в конце. Переименуйте результат в `BASE`.
4. Ещё один **Текст** с токеном. Результат — `TOKEN`.
5. **Повторить для каждого** по **Ввод команды**.
6. Внутри цикла — **Получить содержимое URL**.
   - URL: переменная `BASE` и сразу за ней текст `/api/upload/raw`
   - Метод: POST
   - Заголовки: `X-NearDrop-Token` = `TOKEN`, `X-Filename` = **Элемент повтора → Имя**
   - Тело запроса: **Файл**. Файл — **Элемент повтора**.
7. После цикла — **Показать уведомление**: заголовок `NearDrop`, текст «Отправлено на компьютер».

Если заголовок с именем неудобно собрать, его можно не ставить. Компьютер сохранит `file-<время>.jpg` (или другое расширение по типу содержимого). Сами байты фото на месте.

Если IP сменился, поправьте `BASE`. Можно попробовать `http://ИМЯ-ПК.local:47921`, когда iPhone видит имя mDNS из окна программы.

### Безопасность

- Токен — это пароль. Он лежит в `%APPDATA%\NearDrop\config.json`. **Сменить токен** отзывает старые команды и cookie Safari.
- Имена файлов с телефона превращаются в одно безопасное имя. Путь вроде `..\..\evil.exe` не выйдет из папки приёма. Имена устройств Windows (`CON`, `COM1` и другие) переименовываются.
- Файл пишется под временным именем и переименовывается только когда отправка закончилась. Ничего не запускается.
- Скачивание отдаёт только те файлы, которые вы сами поставили в очередь. Запроса «прочитай любой путь» нет.
- Локальное управление (второй процесс проводника передаёт пути уже запущенной программе) принимает только `127.0.0.1` и секрет этого процесса.
- Токены сравниваются за постоянное время и не попадают в журнал.

### Сборка

Нужен свежий stable Rust. Сборка для Windows — один exe. Он связан с системными библиотеками Windows (у сборки MinGW это в том числе `msvcrt`). Отдельный распространяемый пакет Visual C++, WebView2 и другая среда выполнения не нужны.

```bash
cargo test
cargo build --release --target x86_64-pc-windows-msvc
```

С Linux те же исходники кросс-компилируются:

```bash
rustup target add x86_64-pc-windows-gnu
sudo apt install gcc-mingw-w64-x86-64
cargo build --release --target x86_64-pc-windows-gnu
```

`.cargo/config.toml` включает статический CRT для MSVC и статический libgcc для MinGW, чтобы exe был переносимым.

GitHub Actions (`.github/workflows/ci.yml`) гоняет тесты на Ubuntu и на `windows-latest`: тесты, release-exe, zip и установщик Inno Setup (`packaging/neardrop.iss`). Установщик ставится в профиль пользователя и не просит права администратора. Правило брандмауэра остаётся отдельным действием с повышением прав.

Интерфейс по умолчанию русский. **EN** в заголовке окна включает английский. На странице телефона переключатель такой же.

В окно встроен срез Noto Sans (латиница и кириллица). Шрифт под лицензией SIL Open Font License, файл `assets/fonts/OFL.txt`.
