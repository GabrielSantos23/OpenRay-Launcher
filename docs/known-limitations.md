# Known limitations

## egui port (ADR-002)

### Removed with the Tauri app

The Tauri app was removed on 2026-11-13 (last present at commit 2925cc8). These features existed there and are not in the egui app:

- **Portuguese UI.** Restored in egui (`i18n.rs`): translation happens where text is drawn, so strings missing from `assets/i18n/pt.json` stay English, and user text that matches a UI string or template is shown translated. Accessibility labels stay English.
- **Themes.** Raycast Dark and Raycast Light only, with Follow System; the other bundled themes (Sky, Sunset, Midnight, Dawn, Overcast, Noon) and the Windows accent color are not supported. The light greys for borders are derived, not measured.
- **Moving from the Tauri app.** `latest.json` carries both shapes: top-level `version`/`url`/`signature` (the zip, read by the egui updater) and `platforms.windows-x86_64` (the signed setup exe, which `tauri-plugin-updater` 2.14.0 prefers over the top-level fields). A Tauri install runs the setup with `/P /UPDATE /R`; the setup runs silently, closes Openray, runs the Tauri uninstaller with `/S /UPDATE` (which keeps `%APPDATA%\dev.openray.app`), replaces its Start Menu shortcut, recreates a desktop shortcut only if one existed, repoints the Open at Login value, installs into `%LOCALAPPDATA%\Programs\Openray` and starts it. Not run end to end: it needs a signed release, and the Tauri uninstaller's flags come from its 2.12.3 NSIS template, not from a live run. Users who turned off the Tauri updater still have to install by hand.
- **Installer.** The NSIS setup has no directory page or language choice and doesn't offer a desktop shortcut. Later self-updates replace files but not the uninstall entry, so Settings › Apps keeps showing the installed version. Uninstalling keeps `%APPDATA%\dev.openray.app`. The setup is not code-signed, so SmartScreen may warn. The exe has the app icon but no version resource.
- **FlowKey web commands** (`ui: "web"`): they need a WebView, so they are hidden.
- **Tests of the web layer** (Vitest) went away with it; the logic that was ported has Rust tests in `app/`.

- The egui app in `app/` covers the launcher shell, Applications, Notes (editor plus a basic window), System Actions, Window Management, Web Searches, URL, System Settings pages, Switch Windows, Search Menu Items, Volume Mixer and sound devices, Calculator and its history, Games, Clipboard History, File Search and Quick Look, Quicklinks, Snippets, Run, Emoji & Symbols, Dictionary, Translator, Contacts, Calendar, Script Commands, Focus, Screenshots and Settings (General with Appearance, Language and Updates; FlowKey pages). FlowKey extensions run on QuickJS; see the FlowKey item below.
- **Calculator data sources.** Weather (Open-Meteo), places (Open-Meteo geocoding), routes (routing.openstreetmap.de) and flights (adsbdb, adsb.lol) are free community services without keys; when they are slow or down, the card doesn't appear. Flight cards have no schedule, delay or departure time, and the arrival time is estimated from the live position. Current location needs Windows location services; reverse geocoding uses BigDataCloud's free client endpoint.
- The egui calculator formats money as en-US. It reads Portuguese number words (not English ones), and target dates take ISO, d/m[/y] and month names in English and Portuguese plus christmas/natal, halloween and new year/ano novo; other holidays and weekday names (“next friday”) are not parsed. Dates and currency names follow the Windows display language through ICU, like WebView2 did.
- `<place> time` decides whether to show the loading skeleton from a fixed list of common words (`places::likely_place`): a place name containing one of them waits silently, and an ordinary phrase missing from the list flashes the skeleton once before the geocoder says it is not a place.
- Calculator history day groups and Clipboard History day titles use today's UTC offset for every entry, so entries near midnight can land in the neighbouring day across a DST change.
- The egui loading line follows the documented `loaderClassic` CSS (1 px, ±35 % sweep, 1.5 s, 300 ms delay, 0.3 s fade) but uses a smoothstep instead of the exact CSS ease-in-out curve and the theme foreground as its color; it has not been compared side by side with the reference. It shows only while a view reports loading, not while an action runs. The Information rows scroll under a fixed "Information" title, capped at 148 px as before.
- The egui app draws color emoji only as icons (the emoji grid). Emoji inside titles, subtitles and notes text still render as missing glyphs, because egui's font renderer has no color-font support.
- The egui Create Event date picker (`app/src/date_picker.rs`) has not been compared side by side with Raycast or run live yet; its sizes are approximations. Times are always shown and typed as 24-hour `HH:MM`, and the minute stepper moves in 5-minute steps (any minute can still be typed).
- **FlowKey.** Extensions run in QuickJS (`rquickjs`) with the same consent, data folder and gate as the Tauri app. Missing there: web commands (`ui: "web"`, they need a WebView and are hidden). Interval background commands run on a timer from launch like the Tauri app: the first run is one interval after Openray starts, there is no catch-up after sleep, a run is skipped while consent or required preferences are missing, and disabling the command in Settings does not stop the timer. The file picker field opens the Windows dialog modally from the launcher; date fields use the shared Create Event picker (`YYYY-MM-DD`, date only). Aborting a native call cancels its task, but work already handed to a blocking OS call (a file dialog, a clipboard read) still runs to the end. Accessory tooltips are not shown. Pagination shows a Load More row. The JS host is prebuilt into `app/assets/flowkey-host.js` from `app/js` with `npm run build:host`. A script that runs one JS turn for more than 10 s is interrupted.
- Notes editor: the underline offset (2 px under the baseline) and the inline code chip padding (1 px) are estimates, and neither has been compared side by side with the reference. Quotes hold paragraphs with inline formatting but no lists, headings or code blocks (the reference's blockquote takes any block), so `> - item` loses the quote. A nested numbered list that starts at a number other than 1 is saved as `3. ` under its parent item, which CommonMark reads back as plain text of the parent (the reference's markdown output has the same problem). Code blocks have no syntax highlighting, language picker or copy button, and Shift+Tab does not outdent inside them. Emoji in notes text still render as missing glyphs (see the emoji item above).
- The emoji font is not loaded (it costs about 29 MB), so emoji in app names render as missing glyphs.
- The renderer is wgpu on DX12 only (ADR-002): 178 MB private after start-up and one launcher show on the dev machine, against 113 MB for the glow build in the same test. The difference is the D3D12 runtime and shader compiler. glow was dropped because re-binding its shared OpenGL context to each window cost 17-31 ms per switch on an AMD RX 6500 XT.

## Reference version

- The task brief named Raycast 2.4.0.0, but the machine has **2.8.2.0**. Every finding comes from 2.8.2.0, and `AGENTS.md` now says so.

## Global hotkey

- Replace Start Menu: Ctrl+Esc and clicking the Start button still open Start.
- Hotkeys that swallow keys run in a helper process (`openray.exe --keyboard-hook`). If it dies, Openray restarts it after one second; hotkeys pressed in that second are lost. Snippet typing detection stays in the main process and can miss keys for about a second after an Openray window takes the foreground.

- **Mechanism.** Openray uses a WH_KEYBOARD_LL hook (`src-tauri/src/hotkey.rs`), like the reference.
  - The hook only decides and returns; a dispatcher thread does the work. Doing work inside the hook made Windows drop it after the first press.
  - For Alt and Win chords, an unassigned key (0xE8) is injected so that releasing the modifier does not open the menu bar or Start menu.
- **Shared hotkey.** If another running app hooks the same chord (Raycast, RaycastMini on Alt+Space), the most recently installed hook wins. Raycast appears to re-hook, so the two alternate. Use a different hotkey or quit the other launcher. On the dev machine, Raycast was moved to Ctrl+Alt+Space so that Openray keeps Alt+Space.
- **Settings.** The hotkey is recorded in Settings › General and applies at once. The recorder pauses the hook while it listens. Chords that Windows keeps for itself (Win+L, Ctrl+Alt+Del, some Win+letter shortcuts) never reach the page and cannot be recorded.
- **Startup.** If any saved hotkey in `settings.json` is invalid at startup, none are registered and the tray tooltip says so. The Settings window refuses to save an invalid or duplicate hotkey.

## Settings window

- **Scope.** Only settings that change real behavior are shown: General (Open at Login, Show in System Tray, hotkey), Launcher (Show Openray on), Shortcuts (alias, hotkey, enable per command and extension) and Keyboard (Escape behavior, Escape closes window). Appearance, window mode, interface size, pop-to-root, sensitivity, search history, file search, fallbacks, navigation bindings, hyper key, input source, Advanced and About wait for the features behind them.
- **Open at Login.** It is off until the user turns it on (the reference defaults to on). It points at the running exe, so a debug build registers the debug path.
- **Controls.** Dropdowns and the hotkey recorder are rebuilt from the reference CSS; widths, alignment, blur and open animations are estimates. Sidebar icons are Lucide glyphs on tiles, not Raycast assets. Back and forward only move between pages visited in this session.
- **Size.** The window opens at 1370×836 ≈ (taken from one screenshot) and its size is not remembered.
- **Themes.** The eight bundled themes are available. Theme Studio, custom themes and the reference's contrast-adjusted status colors are not. The native window background is fixed at `#1F1F1F`, so a light theme can flash dark for a frame when a window first paints.
- **Accent.** The accent is read once at startup from `AccentPalette`. Changing it in Windows needs a restart of Openray.
- **Scrollbars.** They take a 10 px gutter instead of overlaying the content, do not widen on hover, and show while hovered instead of while scrolling.
- **Hotkey recorder.** Only modifier + key chords. Single keys, double taps and per-side modifiers are not supported.
- **Command hotkeys.** A hotkey runs the command's primary action through the launcher webview. That webview must have loaded its commands, which happens shortly after startup.

## Widgets

- **AI Agent Usage.** Nothing is sent or requested. Claude's numbers are the ones Claude Code last cached in `~/.claude.json` (`cachedUsageUtilization`), an undocumented field that can change; Codex's are the last `rate_limits` entry in the five newest `~/.codex/sessions` logs. Both only move when the tool itself runs on this machine, so hovering shows their age. A window whose reset time has passed is left out, and "No recent data" shows when none is left.
- **Weather.** Without a city in Settings › Widgets it uses the Windows location. Celsius only.
- **Now Playing.** Shows the session Windows calls current. The cover is drawn as the player supplies it, so a player that adds its own margins or logo to the picture shows them.
- **Layout.** Widgets share the width equally; there is no resize. They are 84 px tall. The weather shows the condition from 220 px of width and the day's range from 300 px, so with three or four widgets it has neither or only the condition.

## Notch

- **Screen.** It shows on the primary monitor only. The launcher grows out of it only when it opens on that monitor; elsewhere it opens as before.
- **Show on hover.** The whole pill area reacts after 150 ms, so it covers what sits there, such as browser tabs. While the launcher is open the notch stays visible beside it, so in this mode the launcher opens without the morph. Over a fullscreen game it stays hidden.
- **Appearance.** Black by default, also in the light theme. Settings › Launcher › Notch Color makes it follow the app's light or dark colors.
- **Screenshots.** The notch is part of what is captured. With it on, a capture waits 320 ms for the closing animation instead of 180 ms.
- **Compared with the NotchNook video.** Messages, AirDrop and file conversion are left out by request. Contents fade instead of blurring, because egui has no blur. The list button shows or hides the lyrics: Windows gives no access to a player's queue. Sizes were read off video frames, so they are approximate.
- **Games.** A window that covers the main screen counts as a game when its program is in a Steam library, is in the list Windows keeps of games it has seen (`GameConfigStore`), or uses exclusive Direct3D fullscreen. A new borderless game that Windows does not know keeps the notch. A program that is in that list by mistake hides it. The check repeats every 2 s.
- **Opening.** Only a click opens it, except that files dragged over it open the File Tray.
- **Closing.** With lyrics showing it covers what is under it until a click outside. The mouse buttons are read every 40 ms, only while the notch is on.
- **Notch widgets.** Order is changed with arrows in Settings, not by dragging. A running timer shows its widget even when it is turned off, so it can be stopped.
- **Permission requests.** Claude Code only; Codex has no such hook. Off until turned on in Settings. Claude's own prompt stays available and the first answer wins. Questions and plan approvals are not shown, because they need more than yes or no. With Openray closed, Claude asks as usual. The switch rewrites Claude's `settings.json` and leaves a copy as `settings.json.openray.bak`; uninstalling Openray does not remove the hook.
- **Agents.** Read from `~/.claude` and `~/.codex`; nothing is sent. Tokens are input plus output, with cached input apart. Cost shows only what Claude Code reports; Codex reports none. Claude's context is shown in tokens, Codex's as a share of its window. A reply is copied, not sent. Completed sessions cover the last day.
- **File tray.** It keeps paths, not copies: a file moved or deleted shows as not found. One file is dragged at a time, as a copy or link.
- **Focus timer.** It stops when Openray closes or the notch is turned off, and is separate from the Focus command.
- **Calendar.** It needs calendar access in Windows, and shows events only; to-dos live in `notch.json`.
- **Volume.** Scrolling changes the default output device's master volume, not the player's own. The level shows only for changes made on the notch. Scrolling up unmutes, as the volume keys do.
- **Lyrics.** Only synced lyrics are shown, and only when the player reports its position and duration to Windows. When the Music page is open, the title, artist and duration go to every service turned on: BiniLyrics, Unison, KuGou, QQ Music and LRCLIB by default; NetEase starts off. These are public but mostly undocumented endpoints and can stop working. Better Lyrics' own service is left out because it needs a browser challenge. Results stay in memory for the last 8 tracks. Backing vocals are not shown.
- **Processor.** Share of one core, release build, measured once on 2026-12-23: 5 % compact with music, 2 % on Home, 14 % with lyrics moving, 3 % on AI Agents, 6 % compact with a working agent (its log is read every 3 s).
- **Memory.** Measured before the pages were added: about 12 MB of private memory more than with the notch off (199 against 187 MB, release build, 2026-12-23); idle CPU stayed under 0.5 % of one core.

## Applications

- **Sources.** Start Menu shortcuts (`.lnk`, `.url`, `.appref-ms` under `%ProgramData%` and `%APPDATA%` Start Menu\Programs) and packaged apps from the shell AppsFolder are indexed.
  - Game launchers and Control Panel items are missing.
  - Packaged apps launch through `shell:AppsFolder`, not `IApplicationActivationManager` as in the reference.
- **Uninstaller filter.** Shortcuts whose name starts with "Uninstall" are skipped. The reference's own filter rule is unconfirmed.
- **Icons.** Icons come from the shell at 22 px × device pixel ratio. They are not cached on disk, so each one is extracted again after a restart. A letter tile shows when extraction fails.
- **Rescans.** The index is re-scanned every time the launcher hides (about 0.4 s in a debug build, off the UI thread). There is no file watcher and no cache.

## Built-in features

- **Calculator.** Math, currency, time zones and colors only. No unit conversions, dates or syntax highlighting. Calculator History has no Show History or Pin Calculation action on the root card. Exchange rates come from open.er-api.com (free, no key, daily updates), cached for 6 hours; without network the last cached rates are used, and with none the currency card does not appear. The math card labels are unverified.
- **Clipboard History.** Text, files and images are kept 7 days (pinned entries forever), the reference default. There is no retention setting, OCR, disabled-apps list, Paste and Keep Window Open, Paste as…, rename or tags. Delete All keeps pinned entries. Two copies of the same content within a second count as one, because one copy can raise several clipboard notifications. Paste Sequentially uses the reference defaults (60 s timeout, newline after text) without settings, ignores copies made in the 2 s around each of its pastes, and puts the newest history item back on the clipboard afterwards.
- **Paste.** Paste actions restore focus to the previous window and send Ctrl+V. Apps that run elevated ignore the injected keys.
- **Emoji.** Names come from Unicode only, so searches match fewer words than the reference. No skin tones or pinned emoji.
- **Notes.** Deleting a note is permanent and asks first; there is no Recently Deleted. No window auto-sizing, Find in Note, Export…, Copy Deeplink, images, zoom or notes settings. Markdown typed as one block (for example pasted plain text) stays plain text until it is retyped, because the live rules run per keystroke. The window size (440×762) and the right-edge spawn rule are estimates.
- **Translator.** Translations come from Google's unofficial free endpoint (`translate.googleapis.com/translate_a/single?client=gtx`), not Raycast's Pro backend. It has no key and no published limits: it can rate-limit or change without notice, and text is sent to Google. Long text is sent as a form body, so there is no URL length limit, but no length cap is enforced. No dictation, text-to-speech, prefill from selected text, quick-translate results in root search, custom translate commands or translator settings. The text does not shrink to fit as in the reference. Source text is not kept between openings. The nav bar height (54 px) and the translation pane's left inset (38 px) are measured from one screenshot, not from the reference CSS.
- **Quicklinks.** No icon picker, tags or `{selection}`; only the first argument gets a field. Import ignores icons and tags, and Export picks a folder instead of a file name. Favicons are fetched from Google's favicon service, and offline a link glyph shows.

## Launcher

- **Position.** The default position rule is approximate: centered horizontally, with the top at 35.3% of the work area (`unk_341f…`). There is no drag-to-move or remembered position.
- **Shown ex-style.** It keeps `WS_EX_TOOLWINDOW` (so it never appears in Alt+Tab) and Tauri's `WS_EX_ACCEPTFILES`. The reference drops TOOLWINDOW while shown.
- **Show and hide.** Show latency was measured only on a debug build at 96 DPI.
- **Uninstall Application.** The uninstaller is found by matching the Start Menu shortcut against the Uninstall registry; a shortcut inside another program's folder resolves to that program, so read the confirmation before accepting.
- **Settings pages.** Only pages in Openray's PageID → ms-settings table appear; names and keywords come from Windows' Settings search cache, so a page Windows hasn't indexed yet is missing.
- **Games.** Only Steam games are detected; Epic, GOG, Riot, EA, Blizzard and Xbox are not. Game actions have no Run as Administrator or quit/restart.
- **Missing UI.** There is no compact mode. Fallbacks are a fixed list (web searches, quicklinks with an argument, and Create Quicklink) without a settings page. Arguments have a field only in Search Quicklinks, not inline in the root search.
- **Leaving a command.** Escape or Backspace on an empty search returns to the root search with its text kept.
- **Pop to root.** The 90 s timeout is fixed; the reference's `popToRootTimeout` setting is not exposed.
- **Action panel.** Configure Command, Configure Extension, Treat as Application and Hide/Quit/Force Quit are not offered. The panel has no noise texture, and its radius and shadow are estimates.
- **App actions.** Show in File Explorer selects the Start Menu shortcut, not its target; the reference behavior is unverified. Packaged apps have no Run as Administrator, Show in File Explorer or Copy Path.
- **Theme.** Only the dark theme exists, and only at the measured 100% DPI.
- **Search input focus.** The search input has no focus ring. This matches the reference, and the caret stays visible.

## Toasts and HUD

- **HUD position.** The HUD position is an approximation (bottom-center, 12 % above the work-area bottom), because the reference rule is unknown (`unk_3a8f3266…`).
- **No HUD trigger yet.** Every current action that toasts keeps the launcher open, so only the footer toast shows. The HUD appears for any toast raised while the launcher is hidden.
- **Footer toast.** There is no toast action menu (Ctrl+T) and no dismiss button.
- **Loader.** The loader only covers command refreshes and running actions. Most refreshes finish before the launcher is shown.

## Search and ranking

- **Matching.** The tiers are prefix > word-start > acronym > substring > subsequence. This is our own heuristic, because the reference algorithm is unknown (`unk_93ec…`).
- **Frecency.** It uses the reference's decay (10-day half-life, floor 1). The +1-per-visit increment is an approximation (`unk_f0ba…`).
- **Suggestions.** Up to 8 entries are shown. The cap is ≈, not measured.

## FlowKey extensions

- **Shared install folder.** Openray reads and installs into `%LOCALAPPDATA%\FlowKey.Shell\extensions`, as `flowkey dev` does, but keeps its own consent and data. Extensions installed by FlowKey ask for permission once in Openray, and uninstalling from Openray removes the folder for FlowKey too.
- **Not implemented:** `system.control` and `windows.list/focus/close` return `methodNotSupported`. Only the opt-in Ctrl+C fallback of `system.selectedText` works (no UI Automation). `image.fetch` does not downscale. The `mediaKeys` flag on detail views and `isDevelopment` are ignored.
- **Arguments** are typed in a header form after choosing the command, not inline in root search.
- **fs scopes** are checked on the path text; a symlink or junction inside a scope that points outside it is followed.
- **OAuth** supports only the `spotify` provider, like FlowKey. It needs the user's own Spotify app client ID (preference, `FLOWKEY_SPOTIFY_CLIENT_ID`, or `spotify-auth.json` in Openray's or FlowKey's data folder) with `http://127.0.0.1/callback` registered.
- **Release build.** The production CSP path (blob worker importing from `flowkey://`, iframe on `flowkey://`) was not checked in a release build; all live checks ran under `tauri dev`.
- **Bundle size.** The renderer imports Lucide's full icon map so extensions can name any icon; the main chunk grew to about 870 kB.

## Spotify Player

- Not exercised signed in: no Spotify client ID was configured for Openray on the dev machine, so every signed-in view and command follows the reference source but is unverified live.
- Start Radio calls `/recommendations`, which Spotify restricted for new apps in November 2024; it may fail with a 404 or 403 for user-created apps.
- The duplicate-check preference and quicklink creation from Add Playing Song to Playlist are left out, because FlowKey has no quicklink launch context.
- Current Track shows a HUD instead of updating the command subtitle.

## Focus

- A session lives in memory: it ends if Openray quits or the computer restarts, and nothing pauses it during sleep.
- Website blocking reads the browser's address bar with UI Automation, so it only works in the listed Chromium and Firefox browsers and was only tested in Edge.
- Blocked apps are asked to close, not force-quit; an app that shows a save prompt stays open behind the overlay.
- No Move to Taskbar, focus statistics, or typed durations.

## Snippets

- Expansion types the text with Unicode key events instead of pasting it, so very long snippets appear gradually, and apps that ignore injected Unicode input (some games, remote desktops) don't receive them.
- Only typed characters are tracked: a mouse click inside the same window doesn't reset what was typed, and keys composed with dead keys (´ + a) are not recorded, so keywords should use plain characters.
- Keywords never expand inside Openray's own windows.
- Not yet: {argument} placeholders, date `format`/`offset` options, {selection}, {browser-tab}, {calculator}, tags, the Snippets settings (expansion on/off, expand within words, disabled apps, response time), Move Up/Down for pinned snippets, Export Snippet for one snippet.

## File Search

- Searches file and folder names only. No content search, no `.gitignore`/`.rayignore` support, no Search Scopes or Ignore Patterns settings, no hidden-files toggle; the index covers only the user folder.
- The index lives in memory and is rebuilt by walking the folder (no file watcher, no NTFS scanner), so new files appear after the next refresh, at most a minute after opening the view.
- Ranking is Openray's own approximation; the reference ranking was not measured.
- Not yet: files in root search, fallback with typed text, Navigate Up/Down and folder sorting, Paste File, Open in Terminal, Show Properties, Rename, Duplicate, Copy To, Move To, Open With, Exclude From Index.
- Recently Used reads the Windows Recent folder; when Windows keeps no recent items, the list shows the newest modified files instead.

## Switch Windows

- Not yet: Minimize to Tray and Hide Application (they need a way to bring hidden windows back), and the Navigation fallback setting.
- Filtered results keep the window order instead of sorting by match score.
- Windows on other virtual desktops are not listed.
- Quit Application only asks the app's windows to close; Force Quit ends the process without saving.

## System Actions

- Not yet: Wi-Fi, Bluetooth and airplane-mode toggles and managers, Energy Saver (its Windows API is undocumented).
- The sound device pickers change the default device through `IPolicyConfig`, an undocumented Windows interface that a future Windows update could change; format, enhancements and enable/disable are not offered.
- Volume Mixer and the active-app commands only see audio sessions on the default output device.
- Command arguments: one per command, and a command hotkey for an argument command does nothing until the launcher is open with the command selected.
- Toggle Night Light edits an undocumented registry blob; on a Windows build with another layout it reports “Unknown Night Light format” and changes nothing. Toggle Camera Mute only flips the app-access privacy switch.
- Quit All Apps only asks windows to close; apps with unsaved work show their own prompts.

## Run

- Run in Shell always uses `cmd /k`; the reference lets you pick the shell.
- Running a command adds it to the Windows Run history (RunMRU), the same list Win+R shows.
- PATH executables and environment variables are read when Openray starts; changes made later appear after a restart.

## Script Commands

- Only the first `@raycast.argument` is asked for. Inline mode runs like compact (no refresh in the root list), and output appears when the script ends, not while it runs.
- Script folders are added from Search Script Commands (Add Script Directory) or when creating a script; there is no settings page to remove one.
- Interpreters (`python`, `node`, `bash`, …) must be on PATH.

## Screenshots

- Print Screen and Alt+Print Screen are taken by Openray by default (Capture Region, Capture Active Window), so Windows' own Print Screen actions and other tools bound to it (ShareX, Snipping Tool) stop receiving them while Openray runs. Clear or change them in Settings → Extensions.
- While the hotkey recorder is open, global hotkeys are paused; if Windows is set to open the Snipping Tool with Print Screen, pressing it there also opens the Snipping Tool.
- Capture uses GDI, so DRM-protected video and some hardware-accelerated overlays come out black. The overlay freezes the screen first, so menus and tooltips open at that moment are included.
- With monitors at different scale factors the overlay uses one scale for the whole virtual screen; selections stay pixel-accurate but the hint and loupe may look larger or smaller on one monitor.
- Not yet: screen recording (video and GIF), scrolling capture, an annotation editor, uploads, capture delay and after-capture settings. Captures always copy the image and save it to the chosen folder (`Pictures\Openray` by default) in a `yyyy-MM` subfolder; the file name pattern can't be changed.
- Scan QR Code reads QR codes only. OCR needs the Windows OCR language pack for the text's language.
- Search Screenshots lists `Pictures\Openray` and `Pictures\Screenshots`; it does not search text inside images.

## Quick Look and Menu Items

- Quick Look shows the preview inside the launcher. With File Explorer tabs, the selection is read from the first tab of the front window.
- Search Menu Items reads only classic Win32 menu bars (msinfo32, Notepad++, older apps). WinUI, ribbon and browser menus are not read.

## Window Management

- Windows of apps running as administrator can't be moved while Openray runs without elevation; the command shows an error.
- Maximize fills the work area and doesn't use the native maximized state.
- The per-command settings (Almost Maximize percentage, Make Smaller/Larger step size, Move Center Window, display Wrap and Keep Aspect Ratio) are not exposed; the reference defaults are used.
- Restore remembers only the frame before the last layout command, and forgets it when Openray restarts.
- Not yet: Resize Window and Move Window (typed arguments), gaps, custom commands and layouts, Save Current Layout, virtual desktops.

## Updates

- Updates need a GitHub release built by `.github/workflows/release.yml` with the repository secret `TAURI_SIGNING_PRIVATE_KEY` (and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` when the key has one). Without a release, every check fails, the failure goes only to the console, and the launcher shows no row.
- The release workflow builds only Windows x64: the portable zip and the NSIS setup.
- Installing shows no download progress.

## Windows on demand

- Settings is created each time it opens, so it opens slower than a window kept alive. Notes is created on first open and reused while open; it keeps its last position and size only until Openray quits.

## Platform

- Built and tested only on Windows 11 x64 at 96 DPI. Windows 10 is untested.
- Idle memory of a release build right after start, before the launcher opens, on this machine: 141 MB private for Openray plus its WebView2 processes (237 MB before 0.1.21). Startup time was not measured.
- WebView2 runs with `--disable-gpu` (saves ~75 MB, the GPU process) and `--process-per-site` (all windows share one renderer, saves ~25 MB per extra window). Rendering is in software; a hang in one window's page affects the others.
- App, Settings page and Steam game lists are cached: a newly installed app can take up to 20 seconds and one more launcher open to appear (uninstalling clears the cache at once).

## Calendar, Contacts and Dictionary

- Raycast ships these three only on macOS (`availability: {macos: "production"}` in 2.8.2.0), so there is no Windows reference to compare side by side. Layout and actions follow the bundled macOS views.
- Calendar and Contacts read the Windows data store (`Windows.ApplicationModel.Appointments` / `Contacts`): the accounts added in Settings > Accounts > Email & accounts. The new Outlook keeps its own data and does not write there, so its calendars and contacts appear only if the same account is also added to Windows.
- My Schedule loads today and the next 30 days. There is no Join Meeting, RSVP, Block Time, Copy Availability or Edit Event, and the calendar filter picks one calendar at a time.
- Create Event has no Attendees field.
- Open in Calendar opens the calendar app (`outlookcal:` or `ms-outlook:`) without selecting the event.
- Contacts have no photos and are not shown in root search. Search Contacts was only checked with an empty contact store; Windows does not let an unpackaged process create a test contact list.
- Define Word needs the internet. English uses Datamuse and the Free Dictionary API (dictionaryapi.dev); Portuguese uses the Portuguese Wiktionary. All are free keyless services without an uptime guarantee. Portuguese suggestions show no definition preview, and Wiktionary templates other than scopes are dropped from the text.
- Only English and Portuguese are offered. Dicionário Aberto was tried for Portuguese and dropped: it follows pre-1990 spelling (“acção”, no “ação”).

## i18n (English / Portuguese)

- **Coverage.** Every shipped window and extension is translated; anything not yet in the pt-BR dictionaries renders as the English string, by design. The FlowKey extensions' own content (names and descriptions installed by the user) is not translated.
- **Numbers.** Calculator results keep the en-US digit grouping (`1,234.56`) for parity with the reference; money amounts and dates follow the chosen language (`pt-BR` when Portuguese).
- **Portuguese queries.** The calculator understands "100 dolares para brl", "100,50 reais em dolares", "10 km em milhas", "hora em brasil" and similar phrases for fixed word lists. Ambiguous currency words (peso, franco, coroa, rupia) are deliberately not mapped. Time-zone aliases cover ldn, nyc, sf, la, sp and hk; San Francisco resolves to Los Angeles because IANA has no San Francisco zone.
- **Unit conversions.** Factors are standard (SI, US customary, CSS at 96 PPI with an optional `at N ppi` modifier for px/em/rem). Months are 30.44 days and years are tropical years, so month/year conversions are approximate. `rem`/`em` assume a 16 px root font size. Time differences and "days until" use the local machine clock.
- **Pinned screenshot window.** The "Pinned Screenshot" native window title is set in Rust and is not translated yet.
