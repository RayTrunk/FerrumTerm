# FAROTERM — Meilenstein 1: Fork-Basis & Rebranding (Design Spec)

**Datum:** 2026-12-12
**Repository:** `E:\gemmini\FAROTERM`
**Basis:** `alacritty` (`0.18.0-dev`, Rust Edition 2024)
**Zielplattform:** Windows-first (Cross-Platform-Kompilierbarkeit bleibt erhalten)

---

## 1. Gesamtkontext & Projekt-Roadmap

FAROTERM ist ein GPU-beschleunigter Terminal-Emulator auf Basis von Alacritty mit dem Ziel, moderne Komfortfunktionen (Tabs und grafische Settings) nachzurüsten, ohne die OpenGL-Rendering-Performance und saubere Architektur von Alacritty zu verlieren.

Das Gesamtprojekt wird in drei aufeinander aufbauende Meilensteine zerlegt (jeweils mit eigenem Design → Plan → Implementierung):

1. **Meilenstein 1 – Fork-Basis & Rebranding (diese Spec):** Eigenständiges FAROTERM-Branding, `faroterm.exe`-Binary, eigener Config-Pfad (`faroterm.toml`), Git-Remote-Setup, verifizierter Windows-Build.
2. **Meilenstein 2 – Tabs-Subsystem:** Multi-Tab-Verwaltung pro `WindowContext` (mehrere `Term`/PTY-Instanzen), GPU-gerenderte Tab-Leiste, Tastatur- & Maussteuerung.
3. **Meilenstein 3 – Settings-Subsystem:** Grafische Settings-Oberfläche mit Live-Reload und kommentar-erhaltender Persistenz über `toml_edit`.

**Projektweite Konvention für Icons (M2/M3 & App-Icon):**
Sobald In-App-Icons benötigt werden (z. B. Tab-Buttons, Settings-UI, späteres App-Icon), werden diese aus **Iconify** (`https://icon-sets.iconify.design/`) bezogen.

---

## 2. Ziel & Scope von Meilenstein 1

### Ziele
- Sauberes **User-Facing Rebranding** auf **FAROTERM**, während interne Workspace-Crates (`alacritty`, `alacritty_terminal`, `alacritty_config`, `alacritty_config_derive`) ihre Crate-Namen behalten, um spätere Upstream-Updates (ConPTY, VTE, `winit`, `glutin`) konfliktfrei übernehmen zu können.
- Eigenständiger Konfigurationspfad ohne Fallback auf Alacritty-Konfigurationsdateien.
- Verifizierter Windows-Build (`cargo build --bin faroterm`) und grüne Testsuite (`cargo test --workspace`).

### Bewusst außerhalb des Scopes von Meilenstein 1
- Umbenennung interner Crates, Verzeichnisse oder Rust-Module.
- Erstellung eines neuen `.ico`-App-Icons oder WiX-Installers (folgt separat, sobald ein Iconify-Icon gewählt wird).
- Tabs- oder Settings-UI-Code (folgt in Meilenstein 2 und 3).

---

## 3. Architektur & Komponentenänderungen

### 3.1 Git- & Fork-Setup
- Das beim Klonen angelegte Remote `origin` (`https://github.com/alacritty/alacritty.git`) wird in `upstream` umbenannt.
- Die Entwicklung erfolgt auf einem eigenen Branch `main` (abgezweigt vom aktuellen `upstream/master`-Stand).
- Ein eigenes `origin`-Remote kann jederzeit ergänzt werden, sobald ein GitHub-Repository für FAROTERM angelegt ist.

### 3.2 Cargo & Binary (`alacritty/Cargo.toml`)
- `package.name` bleibt `"alacritty"` (interne Referenzen und Workspace-Dependencies bleiben unverändert).
- Ergänzung von `default-run = "faroterm"` im `[package]`-Abschnitt sowie expliziter Binary-Deklaration:
  ```toml
  [[bin]]
  name = "faroterm"
  path = "src/main.rs"
  ```
- `package.description` wird auf `"FAROTERM - GPU-accelerated terminal emulator based on Alacritty"` aktualisiert.
- `cargo build` bzw. `cargo build --bin faroterm` erzeugt `target/debug/faroterm.exe` (und im Release-Profil `target/release/faroterm.exe`).

### 3.3 App-Identität, CLI, Logging & Windows-Panic-Handler
1. **Fenstertitel & App-Identity (`alacritty/src/config/window.rs`):**
   - `pub const DEFAULT_NAME: &str = "FAROTERM";`
   - Dadurch erhalten neue Fenster standardmäßig Titel und Window-Class `"FAROTERM"`.
2. **CLI-Hilfetexte (`alacritty/src/cli.rs`):**
   - Die `--config-file`-Doc-Comments (die `clap` als CLI-Hilfetext anzeigt) verweisen auf:
     - Windows: `%APPDATA%\faroterm\faroterm.toml`
     - macOS: `$HOME/.config/faroterm/faroterm.toml`
     - Linux/Unix: `$XDG_CONFIG_HOME/faroterm/faroterm.toml`
3. **Logging (`alacritty/src/logging.rs`):**
   - `"faroterm"` wird in `ALLOWED_TARGETS` aufgenommen. *Begründung:* Durch `[[bin]] name = "faroterm"` lautet das Crate-Log-Target in `src/main.rs` und allen Submodulen `faroterm` statt `alacritty`; ohne diesen Eintrag würden Log-Meldungen der Binary durch `is_allowed_target()` herausgefiltert.
   - Log-Dateiname im Temp-Ordner: `FAROTERM-<pid>.log`.
   - Umgebungsvariablen: `FAROTERM_LOG` und `FAROTERM_EXTRA_LOG_TARGETS`.
4. **Windows-Panic-Dialog (`alacritty/src/panic.rs`):**
   - `MessageBoxW`-Titel wird von `"Alacritty: Runtime Error"` auf `"FAROTERM: Runtime Error"` geändert.

### 3.4 Eigenständige Konfiguration (`alacritty/src/config/mod.rs`)
- **Kein Fallback auf `alacritty.toml`:** FAROTERM und eine parallel installierte Alacritty-Instanz beeinflussen sich nicht gegenseitig.
- **Neuer kanonischer Pfad-Helper:**
  ```rust
  pub fn default_config_path() -> Option<PathBuf>
  ```
  - Windows (`#[cfg(windows)]`): `dirs::config_dir().map(|path| path.join("faroterm").join("faroterm.toml"))` (entspricht `%APPDATA%\faroterm\faroterm.toml`).
  - Nicht-Windows (`#[cfg(not(windows))]`): `$XDG_CONFIG_HOME/faroterm/faroterm.toml` bzw. `$HOME/.config/faroterm/faroterm.toml`.
  - Dieser Helper dient bereits als stabile Schnittstelle für **Meilenstein 3 (Settings-UI)**, um beim erstmaligen Speichern eine neue `faroterm.toml` am richtigen Ort anzulegen.
- **`installed_config(suffix: &str) -> Option<PathBuf>`:**
  - Windows: sucht ausschließlich nach `%APPDATA%\faroterm\faroterm.<suffix>` und gibt `Some(path)` nur zurück, wenn die Datei existiert.
  - Nicht-Windows: analoge Suche mit Prefix/Dateiname `faroterm` (`faroterm.<suffix>`).

---

## 4. Fehlerbehandlung & Edge Cases

- **Nicht vorhandene `faroterm.toml`:** Verhalten bleibt identisch zu Alacritty — FAROTERM startet sauber mit `UiConfig::default()` und loggt `No config file found; using default`.
- **Clippy & Strict Lints:** `alacritty/src/main.rs` erzwingt `#![deny(clippy::all, clippy::if_not_else, clippy::enum_glob_use)]`. Alle Änderungen müssen warnungsfrei kompilieren.
- **Bestehende Tests mit hartkodierten Strings:** Falls bestehende Unit-Tests `"Alacritty"` als Default-Titel/Class erwarten, werden diese gezielt auf `"FAROTERM"` aktualisiert.

---

## 5. Test- & Verifikationsstrategie

1. **Unit-Tests:**
   - `config::default_config_path()` endet auf `faroterm/faroterm.toml` (plattformunabhängig über `Path::ends_with`).
   - `window::DEFAULT_NAME == "FAROTERM"` und `Identity::default().title == "FAROTERM"`.
   - `logging::is_allowed_target(Level::Info, "faroterm") == true`.
2. **Workspace-Testsuite:**
   - `cargo test --workspace` muss vollständig grün durchlaufen.
3. **Windows-Binary-Build & Smoke-Test:**
   - `cargo build --bin faroterm` erzeugt `target/debug/faroterm.exe`.
   - `target\debug\faroterm.exe --version` und `target\debug\faroterm.exe --help` zeigen FAROTERM-Beschreibung und `%APPDATA%\faroterm\faroterm.toml`.
