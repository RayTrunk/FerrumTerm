# FAROTERM — Meilenstein 3: Settings-Subsystem, Bundled Fonts & Tab-Bar Polish (Design Spec)

**Datum:** 2026-12-13
**Repository:** `E:\gemmini\FAROTERM` (Branch `main`)
**Basis:** FAROTERM Meilenstein 2 (`7378a826`, inkl. Tabs, Iconify Lucide GPU-Icons, Smart Right-Click `CopyOrPaste` & FAROTERM-Leuchtturm-App-Icon)
**Zielplattform:** Windows-first (Cross-Platform-Kompilierbarkeit bleibt erhalten)
**Folge-Meilenstein (geplant):** Meilenstein 4 — MSIX Installer für Windows

---

## 1. Ziel & Scope

Meilenstein 3 rüstet FAROTERM mit einem nativen, GPU-gerenderten **In-App Settings-Panel** auf Alacrittys OpenGL-Renderer (GLSL3 / GLES2) aus, bringt kuratierte OFL-1.1-Terminal-Schriftarten direkt mit, verbessert Fenstertitel & Tab-Leisten-Optik, erkennt PowerShell 5 vs. PowerShell 7 automatisch und bietet eine per-User Windows-Explorer-Integration („In FAROTERM öffnen“).

### Im Scope
1. **Tab-Leisten- & Fenster-Polish:**
   - `window.dynamic_title` Standardwert auf `false` → OS-Fenstertitel bleibt sauber `FAROTERM` statt `C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe` (in den Settings optional einschaltbar).
   - Smarte Tab-Titel-Formatierung (`format_tab_title`): kürzt Windows-Programm-Pfade (z. B. `C:\...\powershell.exe` → `powershell`, `C:\...\pwsh.exe` → `pwsh`), während benutzerdefinierte OSC-Titel unverändert bleiben.
   - Angenehmerer Standard-Innenabstand `window.padding` (`6 x 4` px statt `0 x 0`).
   - Fest rechts in der Tab-Leiste verankerter **Settings-Button** mit dem bereits gebündelten **Iconify `lucide:settings`**-Icon (`TabBarHit::Settings`).
   - Dezentes mittiges **`FAROTERM`**-Branding-Label in der freien Mitte der Tab-Leiste (blendet sich automatisch aus, sobald Tabs oder Buttons den Platz brauchen).
2. **In-App GPU-Settings-Panel (`alacritty/src/settings/`):**
   - Öffnen/Schließen per Klick auf `⚙` in der Tab-Leiste oder Shortcut **`Ctrl + ,`** (`Action::ToggleSettings`).
   - 5 Kategorien: **Appearance**, **Font**, **Cursor**, **Tabs & Window**, **Shell & Scroll**.
   - 6 kuratierte Farbschema-Presets (*FAROTERM Dark*, *Tokyo Night*, *Catppuccin Mocha*, *Gruvbox Dark*, *One Dark*, *Solarized Light*).
   - Sofortige **Live-Vorschau** im Terminal dahinter bei jeder Änderung.
   - Kommentar-erhaltendes Speichern nach `%APPDATA%\faroterm\faroterm.toml` via `toml_edit` und `config::default_config_path()`.
   - Vollständiges Undo bei Schließen/Abbrechen (`Esc` / `×` / Klick auf Backdrop) ohne Speichern.
   - Bedienbar per Maus **und** Tastatur (`↑/↓/←/→/Enter/Esc/Tab`), mit sauberer Input-Isolation gegenüber dem Terminal.
3. **PowerShell 5 / PowerShell 7 Auto-Detection (`alacritty/src/settings/shells.rs`):**
   - Erkennt installierte Shells auf Windows (`Auto`, `PowerShell 5 (powershell.exe)`, `PowerShell 7 (pwsh.exe)`, `Command Prompt (cmd.exe)`, `WSL (wsl.exe)`).
   - Zeigt PowerShell 5 vs. PowerShell 7 klar unterscheidbar im Settings-Menü und speichert `[terminal.shell] program = "..."` in `faroterm.toml`.
4. **Gebündelte OFL-1.1-Terminal-Schriftarten (`alacritty/res/fonts/` + `alacritty/src/fonts.rs`):**
   - Bundled Static TTFs (SIL Open Font License 1.1): **JetBrains Mono** (Regular, Bold, Italic, BoldItalic), **Cascadia Mono** (Regular, Bold), **Fira Code** (Regular, Bold).
   - Zero-Admin Per-User-Registrierung unter Windows beim Start vor `Display::new` (`%LOCALAPPDATA%\Microsoft\Windows\Fonts\` + `HKCU\Software\Microsoft\Windows NT\CurrentVersion\Fonts` + `AddFontResourceW`), damit DirectWrite (`crossfont`) alle 3 Familien sofort ab dem ersten Start findet.
   - Neuer Windows-Standard-Font: `JetBrains Mono` (mit `Consolas`, `Cascadia Mono`, `Fira Code` direkt 1 Klick im Settings-Menü entfernt).
5. **Windows-Explorer-Kontextmenü-Schalter („In FAROTERM öffnen“):**
   - Per-User-Registry-Integration (keine Admin-Rechte) unter `HKCU\Software\Classes\Directory\Background\shell\FAROTERM` und `HKCU\Software\Classes\Directory\shell\FAROTERM` mit `faroterm.exe`-Icon und `--working-directory "%V"`.
   - Direkt als Toggle in **Shell & Scroll** im Settings-Menü umschaltbar (An/Aus).
6. **Lizenz-Hygiene:**
   - `THIRD_PARTY_NOTICES.md` im Repo-Root mit sauberer Attribution: Alacritty (`Apache-2.0`), FAROTERM-Erweiterungen (`MIT OR Apache-2.0`), `resvg` (`MPL-2.0`), Lucide Icons (`ISC`), JetBrains Mono / Cascadia Mono / Fira Code (`OFL-1.1`).

### Bewusst außerhalb des Scopes (YAGNI)
- MSIX-Packaging und Windows-11-COM-Default-Terminal-Delegation (geplant als **Meilenstein 4**).
- Freier Keybinding-Editor oder 16-Farben-Einzel-Color-Picker (Theme-Presets decken 95% des Alltags ab; manuelle Overrides in `faroterm.toml` bleiben durch `toml_edit` unberührt).
- Suche/Filter-Box innerhalb des Settings-Panels.

---

## 2. Architektur & Komponenten

### 2.1 Tab-Leisten-Polish, Fenstertitel & Shortcuts
- **`alacritty/src/config/window.rs`:**
  - `WindowConfig::default()`: `dynamic_title: false`, `padding: Delta { x: 6, y: 4 }`.
- **`alacritty/src/tabs/mod.rs`:**
  - `pub fn format_tab_title(raw: &str) -> String`:
    - Erkennt Windows-Executable-Pfade (endet case-insensitiv auf `.exe` und enthält `\` oder `/`): extrahiert den Dateinamen ohne `.exe` (z. B. `C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe` → `"powershell"`).
    - Bei leeren Strings Fallback `"FAROTERM"`; alle anderen Titel (z. B. `vim Cargo.toml`, `git status`) werden getrimmt und unverändert zurückgegeben.
- **`alacritty/src/tabs/bar.rs`:**
  - Neue `TabBarHit::Settings` Variante (`is_interactive()` liefert `true`).
  - `TabBarLayout` erhält:
    - `pub settings_rect: Option<TabBarRect>` (ganz rechts verankert, `width = top_inset`, `x = window_width - button_size`)
    - `pub settings_icon_rect: Option<TabBarRect>` (zentriertes `14px * scale` Icon für `IconId::Settings`)
    - `pub brand_label: Option<TabBarRect>` (zentrierte Textfläche für `"FAROTERM"`, nur `Some(...)`, wenn zwischen dem rechten Rand von `new_tab_rect` und dem linken Rand von `settings_rect` genug freier Raum liegt, sodass `"FAROTERM"` mittig im Fenster ohne Überlappung mit Tabs oder Buttons steht!)
  - `available_for_tabs` berücksichtigt sowohl `new_tab_rect` als auch `settings_rect` am rechten Rand (`window_width - 2.0 * button_size`).
  - `TabBarLayout::hit_test` prüft `Settings` vor `EmptyBar`.
- **`alacritty/src/config/bindings.rs` & `alacritty/src/input/mod.rs`:**
  - Neue `Action::ToggleSettings` Variante.
  - Windows/Linux Standard-Binding in `common_keybindings()`: `",", ModifiersState::CONTROL; Action::ToggleSettings;` (auf macOS analog `SUPER + ,`).
  - Neues `TabCommand::ToggleSettings` (oder `ActionContext::toggle_settings()`), damit Öffnen/Schließen immer lock-frei nach dem `Term`-Guard ausgeführt wird.

### 2.2 Settings-Datenmodell & State (`alacritty/src/settings/mod.rs`)
- **`SettingsCategory`:**
  ```rust
  #[derive(Debug, Copy, Clone, PartialEq, Eq)]
  pub enum SettingsCategory {
      Appearance,
      Font,
      Cursor,
      TabsAndWindow,
      ShellAndScroll,
  }
  ```
- **`SettingsDraft`:** Reine, klonbare Struktur mit allen editierbaren Feldern:
  - `theme_preset: Option<usize>` (Index in `THEME_PRESETS`, `None` = Custom aus `faroterm.toml`)
  - `opacity_percent: u8` (`50..=100`, 5%-Schritte)
  - `padding_x: u16`, `padding_y: u16` (`0..=24`, 2px-Schritte)
  - `font_family: String`
  - `font_size_half_pt: u16` (`16..=56` entspricht `8.0..=28.0` pt in `0.5pt`-Schritten — exakte Ganzzahl-Arithmetik ohne Float-Drift!)
  - `cursor_shape: CursorShape` (`Block`, `Underline`, `Beam`)
  - `cursor_blinking: Blinking` (`Never`, `Off`, `On`, `Always`)
  - `tab_bar_visibility: TabBarVisibility` (`Always`, `Auto`, `Never`)
  - `dynamic_title: bool`
  - `scrolling_history: u32` (Presets: `1_000`, `5_000`, `10_000`, `50_000`, `100_000`)
  - `shell_program: Option<String>` (`None` = System-Default, sonst z. B. `"powershell.exe"`, `"C:\\Program Files\\PowerShell\\7\\pwsh.exe"`, `"cmd.exe"`, `"wsl.exe"`)
  - `explorer_context_menu: bool` (nur Windows — liest aktuellen HKCU-Status beim Öffnen)
- **`SettingsDraft::from_config(config: &UiConfig, explorer_menu_enabled: bool) -> Self`**
- **`SettingsDraft::apply_to_config(&self, base: &UiConfig) -> UiConfig`** (erzeugt sofort das Live-Vorschau-`UiConfig`, inkl. vollständiger Theme-Palette bei gesetztem `theme_preset`!).
- **`SettingsState`:**
  - `open: bool`
  - `category: SettingsCategory`
  - `selected_row: usize` (Tastatur-Fokus innerhalb der aktiven Kategorie)
  - `hovered: Option<SettingsHit>`
  - `draft: SettingsDraft`
  - `original_config: Option<Rc<UiConfig>>` (Backup für sauberes Undo bei Abbruch!)
  - `original_explorer_menu: bool`
  - `available_shells: Vec<ShellOption>`
  - `available_fonts: Vec<String>` (gebündelte Fonts + `Consolas` + aktueller Config-Font, dedupliziert)
  - `dirty: bool` (ungespeicherte Änderungen seit Öffnen/Speichern)
  - `status_message: Option<String>` (z. B. `"Saved to faroterm.toml"` oder Fehlermeldung)

### 2.3 Theme-Presets (`alacritty/src/settings/presets.rs`)
6 kuratierte Presets als statische Konstanten `pub const THEME_PRESETS: &[ThemePreset]`:
1. **FAROTERM Dark** (tiefes Marine-Anthrazit `#0f172a` Hintergrund, `#e2e8f0` Vordergrund, Cyan `#38bdf8` Akzent — passend zum Leuchtturm-Icon!)
2. **Tokyo Night** (`#1a1b26` / `#c0caf5`)
3. **Catppuccin Mocha** (`#1e1e2e` / `#cdd6f4`)
4. **Gruvbox Dark** (`#282828` / `#ebdbb2`)
5. **One Dark** (`#282c34` / `#abb2bf`)
6. **Solarized Light** (`#fdf6e3` / `#657b83`)

Jedes Preset liefert `primary` (`background`, `foreground`), `normal` (8 ANSI-Farben) und `bright` (8 ANSI-Farben) + `match_preset(&Colors) -> Option<usize>` (vergleicht `primary.background` + `primary.foreground` + `normal.blue`).

### 2.4 Kommentar-erhaltende TOML-Persistenz (`alacritty/src/settings/persistence.rs`)
- Nutzt `toml_edit::DocumentMut` (`toml_edit 0.24.0` ist bereits in `[workspace.dependencies]`!).
- `pub fn save_draft_to_path(path: &Path, draft: &SettingsDraft) -> Result<(), String>`:
  1. Liest bestehenden Dateiinhalt falls vorhanden, parst als `DocumentMut` (sonst leeres `DocumentMut::new()`).
  2. Erzeugt fehlende Tabellen (`[window]`, `[window.padding]`, `[font]`, `[font.normal]`, `[cursor.style]`, `[tabs]`, `[scrolling]`, `[terminal]`, `[colors.primary]`/`[colors.normal]`/`[colors.bright]` nur wenn `theme_preset.is_some()`).
  3. Setzt gezielt die geänderten Werte (ohne bestehende Kommentare, Leerzeilen oder sonstige Sektionen wie `[[keyboard.bindings]]` anzutasten!).
  4. Bei `shell_program == None`: entfernt `terminal.shell` sauber (falls vorhanden).
  5. Erstellt Elternverzeichnis (`fs::create_dir_all`), schreibt atomisch über temporäre Datei im selben Ordner + Rename/Replace (unter Windows Fallback auf direktes Schreiben, falls Rename über bestehende Datei `AlreadyExists` liefert: `fs::write` oder `tempfile::NamedTempFile::persist`).
- `pub fn save_draft(draft: &SettingsDraft) -> Result<PathBuf, String>`: nutzt `crate::config::default_config_path()` (`%APPDATA%\faroterm\faroterm.toml`).

### 2.5 PowerShell 5 / PowerShell 7 Auto-Detection (`alacritty/src/settings/shells.rs`)
- `pub struct ShellOption { pub label: String, pub program: Option<String>, pub available: bool }`
- `pub fn detect_available_shells() -> Vec<ShellOption>`:
  - Immer an Position 0: `Auto (System Default)` (`program: None`, `available: true`).
  - Windows (`#[cfg(windows)]`):
    - **PowerShell 5:** prüft `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe` und `PATH` (`powershell.exe`).
    - **PowerShell 7:** prüft `PATH` (`pwsh.exe`), `%ProgramFiles%\PowerShell\7\pwsh.exe` und `%ProgramFiles%\PowerShell\7-preview\pwsh.exe`.
    - **Command Prompt:** prüft `%SystemRoot%\System32\cmd.exe` / `PATH` (`cmd.exe`).
    - **WSL:** prüft `%SystemRoot%\System32\wsl.exe` / `PATH` (`wsl.exe`).
  - Nicht-Windows (`#[cfg(not(windows))]`): prüft `$SHELL`, `/bin/zsh`, `/bin/bash`, `/bin/sh`.
  - Pure testbare Hilfsfunktion `detect_shells_with(probe: impl Fn(&str) -> Option<PathBuf>) -> Vec<ShellOption>` für deterministische Unit-Tests!

### 2.6 Per-User Windows-Explorer-Kontextmenü (`alacritty/src/settings/explorer.rs`)
- Nur unter `#[cfg(windows)]` aktiv (Non-Windows liefert sauberen No-Op-Stub `is_supported() -> false`):
- Nutzt `windows-sys` (`Win32_System_Registry`, bereits im Dependency-Baum!) ohne externe Crates:
  - Schreibt/löscht ausschließlich unter `HKEY_CURRENT_USER` (keine Admin-Rechte):
    - `Software\Classes\Directory\Background\shell\FAROTERM` (Default: `"In FAROTERM öffnen"`, `Icon`: `"<exe_path>,0"`)
      - `\command` (Default: `"\"<exe_path>\" --working-directory \"%V\""`)
    - `Software\Classes\Directory\shell\FAROTERM` (Default: `"In FAROTERM öffnen"`, `Icon`: `"<exe_path>,0"`)
      - `\command` (Default: `"\"<exe_path>\" --working-directory \"%V\""`)
  - `pub fn is_explorer_context_menu_enabled() -> bool`
  - `pub fn set_explorer_context_menu_enabled(enabled: bool) -> Result<(), String>`
  - Beim **Speichern** im Settings-Panel wird der Registry-Zustand nur dann aktualisiert, wenn `draft.explorer_context_menu != original_explorer_menu` (bei Abbruch bleibt die Registry komplett unberührt!).

### 2.7 Gebündelte OFL-1.1-Schriftarten (`alacritty/res/fonts/` + `alacritty/src/fonts.rs`)
- Gebündelte TTF-Dateien (alle SIL OFL 1.1, via `include_bytes!`):
  - `alacritty/res/fonts/JetBrainsMono-Regular.ttf`, `JetBrainsMono-Bold.ttf`, `JetBrainsMono-Italic.ttf`, `JetBrainsMono-BoldItalic.ttf`
  - `alacritty/res/fonts/CascadiaMono-Regular.ttf`, `CascadiaMono-Bold.ttf`
  - `alacritty/res/fonts/FiraCode-Regular.ttf`, `FiraCode-Bold.ttf`
- `alacritty/src/fonts.rs`:
  - `pub const BUNDLED_FONT_FAMILIES: &[&str] = &["JetBrains Mono", "Cascadia Mono", "Fira Code"];`
  - `pub fn ensure_bundled_fonts_installed()` (aufgerufen ganz am Anfang von `alacritty()` in `main.rs`, **vor** `Display::new` / `DirectWriteRasterizer::new`):
    - Unter Windows: Zielordner `%LOCALAPPDATA%\Microsoft\Windows\Fonts` (`dirs::data_local_dir().join("Microsoft\\Windows\\Fonts")`).
    - Extrahiert jede `.ttf`-Datei idempotent (nur wenn fehlend oder abweichende Dateigröße) über testbare Hilfsfunktion `extract_fonts_to_dir(dir: &Path) -> Result<Vec<PathBuf>, io::Error>`.
    - Registriert jeden Eintrag in `HKCU\Software\Microsoft\Windows NT\CurrentVersion\Fonts` (`"<DisplayName> (TrueType)" = "<full_path>"`) und ruft Win32 `AddFontResourceW` auf (Zero-Admin, ab Windows 10 1809 direkt für DirectWrite sichtbar!).
  - Standard-Font unter Windows (`alacritty/src/config/font.rs`): `JetBrains Mono` (fällt bei unerwartetem DirectWrite-Fehler automatisch auf Alacrittys bestehenden Fallback zurück).

### 2.8 Panel-Layout, GPU-Rendering & Input (`alacritty/src/settings/layout.rs`, `display/mod.rs`, `window_context.rs`)
- **Layout (`alacritty/src/settings/layout.rs`):**
  - Rein geometrisch & 100% unit-testbar (analog `tabs/bar.rs`).
  - Zentrierte Karte im Bereich `y >= top_inset`:
    - Breite: `(window_width - 48 * scale).clamp(320 * scale, 680 * scale)`
    - Höhe: `(available_h - 36 * scale).clamp(260 * scale, 460 * scale)`
    - Kopfzeile: Iconify `lucide:settings` + `"FAROTERM Settings"` + Close-Button (`lucide:x`)
    - Linke Sidebar (`~150 * scale`): die 5 Kategorien (klickbar + aktives Highlight)
    - Rechter Inhaltsbereich: pro Setting-Zeile Label links + interaktive Controls rechts (`< Value >` Stepper-Buttons bzw. Toggle-Pill; bei Opacity zusätzlich ein visueller Fortschrittsbalken)
    - Footer: links Statusmeldung / `"Unsaved changes"`-Indikator, rechts Buttons **`Reset`**, **`Cancel`**, **`Save`** (Akzentfarbe)
  - `hit_test(x, y) -> SettingsHit` (`OutsideBackdrop`, `Close`, `Category(cat)`, `RowPrev(row)`, `RowNext(row)`, `RowToggle(row)`, `Save`, `Reset`, `Cancel`, `PanelBody`).
- **GPU-Rendering (`Display::draw_settings_overlay`):**
  - Wird in `Display::draw` nur gezeichnet, wenn `settings.open == true` (0 Overhead im Normalbetrieb!).
  - Zeichnet halbtransparenten Backdrop (`alpha = 0.55`), Karten-Hintergrund, Rahmen, Sidebar, Hover-/Fokus-Highlights, Fortschrittsbalken und Buttons über `RectRenderer`, Texte über `Renderer::draw_string_at_pixel` und Icons (`Settings`, `Close`) über `IconRenderer`, danach Restore via `self.renderer.resize(&size_info)`.
- **Input-Isolation (`WindowContext::handle_event`):**
  - Solange `self.settings.open == true`:
    - Tab-Leiste (`y < top_inset`) bleibt klickbar (inkl. Klick auf `⚙` zum Schließen).
    - Maus-Events im Bereich `y >= top_inset` gehen ausschließlich an `SettingsState` (Hover, `CursorIcon::Pointer`, Klicks auf Kategorien/Stepper/Buttons/Backdrop).
    - Tastatur-Events gehen ausschließlich an `SettingsState` (`Esc` → Abbrechen & Undo; `Up`/`Down` → Zeile wechseln; `Left`/`Right` → Wert ändern; `Tab` / `Shift+Tab` → Kategorie wechseln; `Enter`/`Space` → Toggle oder Save; `Ctrl+,` → Schließen).
    - Keine dieser Eingaben erreicht den aktiven `Term`/PTY!
  - Nach erfolgreichem **Speichern** wird zusätzlich `ConfigMonitor` berücksichtigt: falls die `faroterm.toml` erstmals angelegt wurde, aktualisiert `WindowContext` direkt `self.config` (und sendet ein `EventType::ConfigSaved(path)` an `Processor`, damit `Processor.config` und `ConfigMonitor` die neue Datei sofort tracken!).

---

## 3. Fehlerbehandlung & Edge Cases

- **Font-Extraktion oder Registry-Zugriff schlägt fehl:** Wird per `log::warn!` geloggt, crasht niemals den Start; FAROTERM nutzt sauber verfügbare System-Fonts (`Consolas`).
- **`faroterm.toml` Schreibfehler (z. B. schreibgeschützte Datei):** Fehlermeldung wird im Panel-Footer angezeigt (`status_message`), Live-Vorschau bleibt erhalten, kein Crash.
- **Unbekannte / manuell konfigurierte Werte in `faroterm.toml`:** `theme_preset = None` (`"Custom"`), benutzerdefinierter Font-Name oder Shell-Pfad wird in `available_fonts` / `available_shells` aufgenommen und beim Speichern nicht versehentlich überschrieben, solange der Nutzer ihn nicht ändert.
- **Sehr kleines Fenster:** Panel-Layout nutzt `.clamp(...)` und `.max(0.0)` ohne Panic oder Overflow; schneidet Texte sauber mit `StrShortener` ab.
- **Strict Lints:** Alle neuen und geänderten Dateien kompilieren unter `#![deny(clippy::all, clippy::if_not_else, clippy::enum_glob_use)]` mit **0 Warnungen** (keine übriggebliebenen `#[allow(dead_code)]`).

---

## 4. Test- & Verifikationsstrategie

1. **Unit-Tests (TDD pro Modul):**
   - `tabs::tests`: `format_tab_title` (Windows-`.exe`-Pfade, Unix-Pfade, leere Titel, normale Titel).
   - `tabs::bar::tests`: `TabBarHit::Settings` rechts, mittiges `brand_label` sichtbar bei ausreichend Breite & ausgeblendet bei Kollision mit Tabs/Buttons.
   - `settings::presets::tests`: alle 6 Presets vollständig, `match_preset` erkennt jedes Preset exakt und liefert `None` für Custom-Farben.
   - `settings::persistence::tests`: `toml_edit` Roundtrip in `tempfile::tempdir()` erhält Kommentare + `[[keyboard.bindings]]`, legt Erst-Config inkl. Ordner an, entfernt `terminal.shell` bei `None`, speichert alle Felder korrekt und ist anschließend valide mit `toml::from_str::<UiConfig>` deserialisierbar!
   - `settings::shells::tests`: `detect_shells_with` unterscheidet PowerShell 5, PowerShell 7, CMD, WSL und blendet nicht vorhandene sauber aus / markiert sie korrekt.
   - `settings::layout::tests` & `settings::tests`: Hit-Testing für Sidebar, Stepper, Buttons, Backdrop; Tastatur-Navigation; Live-Apply + Undo-Rollback bei Abbruch.
   - `fonts::tests`: Alle gebündelten TTF-Assets haben gültigen TrueType-Header, `extract_fonts_to_dir` extrahiert alle Dateien idempotent in ein Temp-Verzeichnis.
2. **Workspace- & Windows-Verifikation:**
   - `cargo test --workspace` komplett grün.
   - `cargo clippy --workspace --all-targets -- --cap-lints warn` mit 0 Warnungen in allen M3-Dateien.
   - `cargo build --bin faroterm` und Live-Desktop-Test auf Windows (Gebündelte Fonts `JetBrains Mono` / `Cascadia Mono` / `Fira Code`, `⚙` & `Ctrl+,`, Live-Theme-/Font-/Padding-/Opacity-Vorschau, PowerShell 5 vs. 7 Auswahl, Speichern nach `%APPDATA%\faroterm\faroterm.toml`, Explorer-Kontextmenü-Toggle, mittiges `FAROTERM` & fester Fenstertitel).
