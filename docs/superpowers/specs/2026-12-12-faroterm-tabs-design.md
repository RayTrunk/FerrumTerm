# FAROTERM — Meilenstein 2: Tabs-Subsystem (Design Spec)

**Datum:** 2026-12-12
**Repository:** `E:\gemmini\FAROTERM` (Branch `main`)
**Basis:** FAROTERM Meilenstein 1 (`153070dc`, Alacritty `0.18.0-dev`, Rust Edition 2024)
**Zielplattform:** Windows-first (Cross-Platform-Kompilierbarkeit bleibt erhalten)

---

## 1. Ziel & Scope

Meilenstein 2 erweitert FAROTERM um ein natives, GPU-beschleunigtes **Tabs-Subsystem** direkt auf Alacrittys OpenGL-Renderer (GLSL3 / GLES2), ohne ein schweres externes UI-Framework in den Terminal-Frame-Loop einzuziehen.

### Im Scope
- Mehrere unabhängige Terminal-/PTY-Sessions (`Tab`) pro Fenster (`WindowContext`).
- Typsicheres `TabId`-Event-Routing für Vorder- und Hintergrund-Tabs.
- Oben platzierte, GPU-gerenderte Tab-Leiste mit konfigurierbarer Sichtbarkeit (`[tabs] visibility = "always" | "auto" | "never"`, Standard: `"always"`).
- Echte **Iconify Lucide**-SVG-Icons (`terminal.svg`, `plus.svg`, `x.svg`; sowie `settings.svg` als Asset-Vorbereitung für M3) über einen DPI-scharfen OpenGL-`IconRenderer` mit `resvg`-Rasterisierung.
- Vollständige Tastatur- und Mausbedienung:
  - Tastatur: `Ctrl+Shift+T` (`CreateNewTab`), `Ctrl+Shift+W` (`CloseTab`), `Ctrl+Tab` (`SelectNextTab`), `Ctrl+Shift+Tab` (`SelectPreviousTab`), `Ctrl+1..9` (`SelectTab1`..`SelectTab9`).
  - Maus: Linksklick (Tab wechseln / `×` schließen / `+` neuer Tab), Mittelklick auf Tab (schließen), Hover-Hervorhebung und Cursor-Wechsel (`Pointer`).
- Live-Reload von `[tabs] visibility` über `faroterm.toml`.

### Bewusst außerhalb des Scopes (YAGNI)
- Drag-and-Drop-Tab-Umsortierung oder Herausziehen eines Tabs in ein neues Fenster.
- Tab-Umbenennen per Doppelklick.
- Split-Panes.
- Eigene `[colors.tabs]`-Konfigurationssektion (Farben werden in M2 automatisch aus `[colors]` abgeleitet).
- Interaktiver Settings-Button / Settings-UI (folgt in Meilenstein 3).

---

## 2. Architektur & Komponenten

### 2.1 Tab-Datenmodell & Manager (`alacritty/src/tabs/mod.rs`)

Ein neues Modul `alacritty/src/tabs/` (`mod.rs` + `bar.rs`) kapselt die gesamte Tab-Verwaltung isoliert von OpenGL-Details:

- **`TabId(u64)`:** Copy/Eq/Hash/Debug Newtype, monoton steigend pro Fenster.
- **`Tab`:** Kapselt genau eine Shell-/PTY-Session:
  - `pub id: TabId`
  - `pub terminal: Arc<FairMutex<Term<EventProxy>>>`
  - `pub notifier: Notifier`
  - `pub title: String` (Standard: `config.window.identity.title`, aktualisiert durch OSC-Title-Events)
  - `pub search_state: SearchState`
  - `pub inline_search_state: InlineSearchState`
  - `pub cursor_blink_timed_out: bool`
  - `#[cfg(not(windows))] pub master_fd: RawFd`
  - `#[cfg(not(windows))] pub shell_pid: u32`
  - **`impl Drop for Tab`:** Sendet `let _ = self.notifier.0.send(Msg::Shutdown);`, damit beim Schließen einzelner Tabs oder beim Fensterschließen jede ConPTY-/PTY-Session sauber terminiert.
- **`TabManager<T = Tab>` (generisch für OpenGL-/PTY-freie Unit-Tests):**
  - Hält `tabs: Vec<T>`, `active: usize`, `next_id: u64`.
  - Methoden:
    - `new(initial: T) -> Self`
    - `len(&self) -> usize`, `is_empty(&self) -> bool`, `active_index(&self) -> usize`
    - `active(&self) -> &T`, `active_mut(&mut self) -> &mut T`
    - `tabs(&self) -> &[T]`, `tabs_mut(&mut self) -> &mut [T]`
    - `next_id(&mut self) -> TabId`
    - `push_and_activate(&mut self, tab: T) -> usize`
    - `select(&mut self, index: usize) -> bool` (ignoriert Indizes `>= len()`, liefert `true` bei Wechsel)
    - `select_next(&mut self) -> bool` (Wrap-Around `(active + 1) % len`)
    - `select_prev(&mut self) -> bool` (Wrap-Around `(active + len - 1) % len`)
    - `close_index(&mut self, index: usize) -> CloseOutcome<T>` (`Closed { removed: T, new_active: usize } | LastTabClosed(T) | InvalidIndex`)
    - `index_by_id(&self, id: TabId) -> Option<usize>` (für `TabManager<Tab>`)
- **`TabCommand`:**
  - `NewTab`, `CloseActiveTab`, `CloseTab(usize)`, `SelectTab(usize)`, `NextTab`, `PreviousTab`.
  - Wird während `input::Processor::handle_event` (während der aktive `Term`-Mutex gelockt ist) in eine `Vec<TabCommand>`-Queue eingereiht und unmittelbar nach dem Freigeben des `MutexGuard<Term>` von `WindowContext::handle_event` ausgeführt. Dadurch entstehen keinerlei Deadlocks oder Borrow-Konflikte.

### 2.2 Event-Routing (`alacritty/src/event.rs` & `alacritty/src/window_context.rs`)

- `EventProxy` speichert `(proxy: EventLoopProxy<Event>, window_id: WindowId, tab_id: TabId)`.
- `EventType::Terminal(TabId, TerminalEvent)` ersetzt `EventType::Terminal(TerminalEvent)` (bzw. `EventProxy::send_event` verpackt `TerminalEvent` immer mit seiner `TabId`).
- Routing in `WindowContext::handle_event`:
  - **Events des aktiven Tabs:** Laufen wie bisher durch `input::Processor` (inkl. `Wakeup`, `Bell`, `ClipboardStore`, `PtyWrite`, `ColorRequest`, `Title`, `ResetTitle`, `CursorBlinkingChange`).
  - **Events eines Hintergrund-Tabs (`tab_id != active_tab.id`):** Werden gezielt vor `input::Processor` verarbeitet:
    - `TerminalEvent::Title(title)` → aktualisiert `tab.title`, markiert `self.dirty = true` (Tab-Leiste neu zeichnen), ändert aber **nicht** den OS-Fenstertitel.
    - `TerminalEvent::ResetTitle` → setzt `tab.title` auf `config.window.identity.title`, markiert `self.dirty = true`.
    - `TerminalEvent::ChildExit(_)` / `TerminalEvent::Exit` → schließt ausschließlich diesen Hintergrund-Tab (ohne Fokus-Verlust, außer Anpassung von `active_index` falls `closed_idx < active_index`).
    - `TerminalEvent::PtyWrite(text)` → schreibt direkt an `tab.notifier.notify(text.into_bytes())`.
    - `TerminalEvent::ColorRequest(index, formatter)` → beantwortet über `display.colors` an `tab.notifier`.
    - `TerminalEvent::Wakeup` / `TerminalEvent::CursorBlinkingChange` → kein Terminal-Redraw nötig, solange der Tab im Hintergrund liegt.
    - `TerminalEvent::Bell` → optional nur `dirty` falls später Indikator gewünscht; löst im Hintergrund keinen Visual-Bell-Flash im aktiven Tab aus.
  - **Events eines bereits geschlossenen Tabs (`index_by_id == None`):** Werden sicher verworfen.
- **Window-Exit-Signal:** Wenn `CloseOutcome::LastTabClosed(_)` eintritt (durch `CloseTab`, `×`, Mittelklick oder `TerminalEvent::Exit` des letzten Tabs) oder bei `WindowEvent::CloseRequested` / `Action::Quit`, wird `EventType::CloseWindow` an `Processor` gesendet, sodass genau dieses Fenster geschlossen wird und `Drop` auf allen `Tab`s deren PTYs sauber beendet.

### 2.3 `SizeInfo` mit `top_inset` (`alacritty/src/display/mod.rs` & `alacritty/src/renderer/`)

- `SizeInfo<T = f32>` erhält das Feld `top_inset: T` (physische Pixel der Tab-Leiste; `0.0` wenn ausgeblendet).
- Sichtbare Tab-Leisten-Höhe bei aktiver Leiste:
  `top_inset = (cell_height * 1.6).max(30.0 * scale_factor).round()`
- Neue Accessoren auf `SizeInfo<T>`:
  - `pub fn top_inset(&self) -> T`
  - `pub fn padding_top(&self) -> T` (`self.padding_y + self.top_inset`)
  - `pub fn padding_bottom(&self) -> T` (`self.padding_y`)
- Berechnung in `SizeInfo::new(...)`:
  - `let available_height = (height - top_inset).max(0.0);`
  - Dynamisches vertikales Padding (falls `dynamic_padding == true`) berechnet sich auf `available_height`.
  - `let lines = (available_height - 2. * padding_y) / cell_height;`
  - `screen_lines = cmp::max(lines as usize, MIN_SCREEN_LINES);`
- **Koordinaten-Konsistenz (alle Aufrufstellen):**
  - OpenGL-Terminal-Viewport (`renderer/mod.rs` `set_viewport`): `gl::Viewport(padding_x, padding_bottom, width - 2*padding_x, height - padding_top - padding_bottom)`.
  - Text-Projektionsmatrix (`renderer/text/mod.rs` `compute_projection`): nutzt `height - padding_top - padding_bottom`.
  - `RectRenderer::update_uniforms`: `viewport_height = size_info.height() - size_info.padding_top()` (korrekte Phasenlage der Zellen-Zeilen in OpenGL-`gl_FragCoord.y` für Underlines/Curly/Dashed).
  - Top-Down-Koordinaten (`SizeInfo::contains_point`, `Mouse::point` in `event.rs`, `cursor.rs`, `rects.rs`, `display/window.rs` IME, `display/mod.rs` Message-Bar, `display/damage.rs`, `message_bar.rs`): nutzen `padding_top()` statt `padding_y()`.
- **Resize aller Tabs:** Wenn sich `size_info` ändert (Fenster-Resize, Font-Größe, DPI-Änderung oder `top_inset`-Wechsel bei `visibility = "auto"` / Config-Reload), ruft `WindowContext` `terminal.resize(size_info)` und `notifier.on_resize(size_info.into())` für **alle** Tabs im `TabManager` auf.

### 2.4 Tab-Leisten-Layout & Hit-Testing (`alacritty/src/tabs/bar.rs`)

Rein geometrisches, OpenGL-freies Modul:

- **`TabBarRect`:** `{ x: f32, y: f32, width: f32, height: f32 }` mit `contains(x: f32, y: f32) -> bool`.
- **`TabSlotLayout`:**
  - `index: usize`
  - `tab_rect: TabBarRect`
  - `icon_rect: Option<TabBarRect>` (`lucide:terminal`, 14px * scale, links im Tab)
  - `title_x: f32`, `title_max_chars: usize`
  - `close_rect: Option<TabBarRect>` (`lucide:x`, 12px * scale, rechts im Tab; bei Tab-Breite unter `80.0 * scale` nur auf aktivem/gehovertem Tab angezeigt, damit Titel lesbar bleiben)
- **`TabBarLayout`:**
  - `bar_rect: TabBarRect` (`0, 0, width, top_inset`)
  - `separator_rect: TabBarRect` (`0, top_inset - 1.0, width, 1.0`)
  - `tabs: Vec<TabSlotLayout>`
  - `new_tab_rect: TabBarRect` (`lucide:plus` Button rechts neben dem letzten Tab, quadratisch `top_inset x top_inset`)
  - `pub fn compute(window_width: f32, top_inset: f32, cell_width: f32, scale_factor: f32, tab_count: usize, active_index: usize, hovered: Option<TabBarHit>) -> Self`
    - Reserviert Platz für `new_tab_rect` am rechten Rand des Tab-Bereichs.
    - Berechnet pro Tab `tab_width = ((available_width / tab_count as f32).clamp(min_tab_width, max_tab_width))` mit `min_tab_width = 72.0 * scale_factor` (bei extrem vielen Tabs auf `available_width / tab_count` skaliert, mindestens `24.0 * scale_factor`), `max_tab_width = 220.0 * scale_factor`.
    - Berechnet `title_max_chars` aus verfügbarer Pixelbreite geteilt durch `cell_width`.
  - `pub fn hit_test(&self, x: f32, y: f32) -> Option<TabBarHit>`
    - Prüft in Prioritätsreihenfolge: `CloseTab(i)` → `Tab(i)` → `NewTab` → `EmptyBar` (falls innerhalb `bar_rect`), sonst `None`.
- **`TabBarState`:** Hält `hovered: Option<TabBarHit>` und das zuletzt berechnete `layout: TabBarLayout` für O(1)-Maus-Hit-Testing.

### 2.5 GPU-Icon-Renderer & Iconify-Assets (`alacritty/src/renderer/icons.rs`, `alacritty/res/icons/`)

- **Vendorte Iconify-Lucide-SVGs** (ISC-Lizenz, Quelle: `https://icon-sets.iconify.design/lucide/`):
  - `alacritty/res/icons/terminal.svg` (`lucide:terminal`)
  - `alacritty/res/icons/plus.svg` (`lucide:plus`)
  - `alacritty/res/icons/x.svg` (`lucide:x`)
  - `alacritty/res/icons/settings.svg` (`lucide:settings`, direkt mitverpackt und getestet als Asset-Vorbereitung für M3)
- **Dependency:** `resvg` (reines Rust, `default-features = false`, keine Text-/System-Font-Features nötig, da Iconify-Icons reine `<path>`/`<line>`/`<rect>`/`<circle>`-Vektoren sind).
- **Rasterisierung (`rasterize_svg(svg: &str, size_px: u32) -> Result<Vec<u8>, String>`):**
  - Parst das SVG mit `resvg::usvg`, skaliert sauber auf `size_px x size_px` und rendert in ein `tiny_skia::Pixmap` (RGBA premultiplied → straight RGBA oder direkt Alpha-Maske für einfaches Theme-Tinting).
  - Re-rasterisiert automatisch, wenn sich `scale_factor` ändert (DPI-Wechsel zwischen Monitoren).
- **OpenGL `IconRenderer`:**
  - Unterstützt sowohl GLSL3 (`330 core`) als auch GLES2 (`100 es`) passend zu `ShaderVersion`.
  - Vertex-/Fragment-Shader zeichnen ein pixelpositioniertes Quad (`x, y, width, height` in Top-Down-Fensterkoordinaten) mit Alpha-Maske aus der Icon-Textur und Uniform `u_color` (`vec4(r, g, b, alpha)`).
  - Aktiviert `gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA)` für die Icon-Draws und stellt anschließend Alacrittys Standard-Blend-Mode (`SRC1_COLOR, ONE_MINUS_SRC1_COLOR` bzw. `SRC_ALPHA, ONE_MINUS_SRC_ALPHA` bei GLES2) wieder her.
- **Tab-Leisten-Rendering in `Display::draw`:**
  - Wenn `size_info.top_inset() > 0.`:
    1. **Hintergrund- & Tab-Rects** via bestehendem `RectRenderer`:
       - Bar-Hintergrund: leicht abgedunkelte/aufgehellte Variante von `colors.primary.background` (heller bei dunklen Themes, dunkler bei hellen Themes).
       - Aktiver Tab: `colors.primary.background` + 2px oberer Akzentstreifen in `colors.normal.blue` (oder `colors.cursor.cursor`).
       - Gehoverter inaktiver Tab / `+`-Button / `×`-Button: dezentes Hover-Highlight.
       - 1px Trennlinie am unteren Rand der Tab-Leiste.
    2. **Tab-Titel** via bestehendem `TextRenderer`:
       - Pro Tab wird ein exakter Pixel-Viewport `gl::Viewport(title_x as i32, (height - y_offset - cell_height) as i32, title_width as i32, cell_height as i32)` mit passender `TextRenderer`-Projektion (`padding = 0`) gesetzt und `draw_string` bei `Point(0, 0)` aufgerufen; nach der Tab-Leiste wird der Terminal-Viewport + Projektion über `self.renderer.resize(&size_info)` sauber wiederhergestellt (kein neuer Text-Shader nötig, exakte Pixel-Positionierung inkl. Subpixel-Antialiasing).
       - Kürzung langer Titel mit `StrShortener` (`ShortenDirection::Right`, `Some('…')`).
    3. **Icons** via `IconRenderer`: `terminal`-Icon links im Tab, `x`-Icon rechts im Tab, `plus`-Icon im `+`-Button.

### 2.6 Konfiguration (`alacritty/src/config/tabs.rs`) & Keybindings (`alacritty/src/config/bindings.rs`)

- **`TabsConfig` (`alacritty/src/config/tabs.rs`):**
  ```rust
  #[derive(ConfigDeserialize, Serialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
  pub enum TabBarVisibility {
      #[default]
      Always,
      Auto,
      Never,
  }

  #[derive(ConfigDeserialize, Serialize, Default, Debug, Clone, PartialEq, Eq)]
  pub struct TabsConfig {
      pub visibility: TabBarVisibility,
  }
  ```
  - Eingebunden in `UiConfig` als `pub tabs: TabsConfig`.
  - Hilfsmethode `pub fn is_bar_visible(&self, tab_count: usize) -> bool`:
    - `Always` → `true`
    - `Auto` → `tab_count > 1`
    - `Never` → `false`
- **`Action`-Varianten in `alacritty/src/config/bindings.rs`:**
  - Alacritty bringt bereits `CreateNewTab`, `SelectNextTab`, `SelectPreviousTab`, `SelectTab1`..`SelectTab9` und `SelectLastTab` mit — wir ergänzen lediglich **`Action::CloseTab`** und verdrahten alle Tab-Actions plattformübergreifend (Windows/Linux; macOS behält sein bestehendes Verhalten).
- **Standard-Tastaturbelegung (Windows & Linux in `common_keybindings`):**
  - `Ctrl + Shift + T` → `Action::CreateNewTab`
  - `Ctrl + Shift + W` → `Action::CloseTab`
  - `Ctrl + Tab` → `Action::SelectNextTab`
  - `Ctrl + Shift + Tab` → `Action::SelectPreviousTab`
  - `Ctrl + 1` .. `Ctrl + 9` → `Action::SelectTab1` .. `Action::SelectTab9`

### 2.7 Maus-Interaktion (`alacritty/src/window_context.rs`)

Vor Übergabe an `input::Processor` prüft `WindowContext` Maus-Events gegen `tab_bar`:
- `WindowEvent::CursorMoved { position, .. }`:
  - Ist `y < top_inset`: berechnet `hit_test(x, y)`, aktualisiert `tab_bar.hovered`, setzt `CursorIcon::Pointer` bei `Tab | CloseTab | NewTab` (sonst `CursorIcon::Default`), markiert `dirty = true` bei Änderung und konsumiert das Event.
  - Ist `y >= top_inset`: setzt `tab_bar.hovered = None` (falls vorher `Some`, `dirty = true`) und reicht Event normal an Terminal weiter.
- `WindowEvent::MouseInput { state: ElementState::Pressed, button, .. }` (bei letzter Cursor-Position mit `y < top_inset`):
  - `MouseButton::Left`: `Tab(i)` → `SelectTab(i)`, `CloseTab(i)` → `CloseTab(i)`, `NewTab` → `NewTab`; Event konsumieren.
  - `MouseButton::Middle`: `Tab(i)` oder `CloseTab(i)` → `CloseTab(i)`; Event konsumieren.
  - `ElementState::Released` innerhalb der Tab-Leiste wird ebenfalls konsumiert (keine verirrten Release-Events im Terminal).
- `WindowEvent::CursorLeft { .. }`: setzt `tab_bar.hovered = None` (bei Änderung `dirty = true`).

---

## 3. Fehlerbehandlung & Edge Cases

- **PTY-Spawn-Fehler bei `NewTab`:** `tty::new(...)` / `PtyEventLoop::new(...)` Fehler wird per `log::error!` protokolliert (erscheint automatisch auch in der Message-Bar); bestehende Tabs laufen stabil weiter.
- **Letzter Tab geschlossen:** `CloseOutcome::LastTabClosed` löst sauberes Schließen genau dieses Fensters aus.
- **Tab-Wechsel:**
  - Vorheriger aktiver Tab erhält `is_focused = false` (bzw. Fokus-Zustand wird synchronisiert), neuer aktiver Tab erhält `is_focused = window_focused`.
  - OS-Fenstertitel wird auf `active_tab.title` aktualisiert (sofern `!preserve_title && config.window.dynamic_title`).
  - `display.damage_tracker.frame().mark_fully_damaged()` und `display.damage_tracker.next_frame().mark_fully_damaged()`, plus `dirty = true`.
- **Visibility-Wechsel (`Auto` bei 1 ↔ 2 Tabs oder Config-Reload):** Aktualisiert `display.pending_update.dirty = true` mit neuem `top_inset`, resized alle Tabs + PTYs.
- **Sehr schmale Fenster (`width < 120px`) oder viele Tabs (> 20):** Alle Berechnungen nutzen `.max(...)` / `.clamp(...)` ohne Division-by-Zero oder Underflow; `+`-Button bleibt stets erreichbar.
- **Strict Lints:** Alle neuen und geänderten Dateien müssen unter `#![deny(clippy::all, clippy::if_not_else, clippy::enum_glob_use)]` warnungsfrei kompilieren.

---

## 4. Test- & Verifikationsstrategie

1. **Unit-Tests (TDD pro Modul):**
   - `tabs::tests`: `TabManager` (push/activate, select, out-of-bounds ignore, next/prev wrap-around, close active/left/right/last, `index_by_id`).
   - `tabs::bar::tests`: `TabBarLayout::compute` & `hit_test` (`Tab`, `CloseTab`, `NewTab`, `EmptyBar`, außerhalb `None`), enge Fensterbreite, viele Tabs, `top_inset == 0.0`.
   - `display::tests`: `SizeInfo::new` mit `top_inset > 0.0` (`padding_top`, `padding_bottom`, `screen_lines`, `contains_point` für `y < padding_top` → `false`, für Grid-Mitte → `true`).
   - `config::tabs::tests`: Default `Always`, TOML-Deserialisierung `"always"`, `"auto"`, `"never"`, `is_bar_visible(1)` vs. `is_bar_visible(2)`.
   - `config::bindings::tests`: Default-Bindings für `CreateNewTab`, `CloseTab`, `SelectNextTab`, `SelectPreviousTab`, `SelectTab1`..`SelectTab9` sowie TOML-Deserialisierung von `CloseTab`.
   - `renderer::icons::tests`: `rasterize_svg` für alle 4 eingebetteten Iconify-Lucide-SVGs (`terminal`, `plus`, `x`, `settings`) liefert valide RGBA-Daten (`width * height * 4` Bytes, nicht-transparente Pixel vorhanden) bei `16px` und `32px`.
2. **Workspace- & Windows-Verifikation:**
   - `cargo test --workspace` komplett grün.
   - `cargo clippy --workspace --all-targets -- --cap-lints warn` mit 0 Warnungen in allen neuen/geänderten Dateien.
   - `cargo build --bin faroterm` sauber gebaut und Live-Desktop-Test auf Windows (Tabs öffnen/wechseln/schließen per Tastatur & Maus, dynamische Shell-Titel, DPI-Schärfe der Iconify-Icons, `faroterm.toml` `[tabs] visibility` Live-Reload).
