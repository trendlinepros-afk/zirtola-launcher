# Languages: the launcher and the game

One language choice, shared by the Zirtola Launcher and Dirt Digger. The player picks it the first
time the launcher starts (English is preselected), and can change it later in the launcher
(Settings > Language) or in the game (Settings > Language). A change in one shows up in the other.

The same text lives in the game repo as `docs/localization.md`; the shared contract (sections 1-4)
must stay identical in both.

## 1. Languages

Same codes and names as the website (zirtola.com, `feat/site-i18n`). Each name is written in its own
language, so a player who can't read English still finds theirs.

| Code    | Name                | Notes |
| ------- | ------------------- | ----- |
| `en`    | English             | default, and the fallback for anything missing |
| `es`    | Español             | |
| `pt-BR` | Português (Brasil)  | |
| `de`    | Deutsch             | longest strings: check layouts in it |
| `fr`    | Français            | |
| `ru`    | Русский             | Cyrillic; long strings too |
| `pl`    | Polski              | |
| `it`    | Italiano            | |
| `tr`    | Türkçe              | |
| `zh-CN` | 简体中文             | Simplified Chinese |
| `ja`    | 日本語               | |

Codes are BCP 47 tags. Readers compare them case-insensitively and accept `_` for `-`
(`pt_br` = `pt-BR`). A bare or regional tag maps to the one we have: `pt`, `pt-PT` -> `pt-BR`;
`zh`, `zh-Hans`, `zh-SG` -> `zh-CN`; `en-GB`, `de-AT`, `es-MX` and so on -> their base language.
Anything else is "no choice": the game plays in English and leaves the file alone; the launcher
asks again on its next start and the player's answer replaces it.

The game uses Unreal culture names inside the engine; it maps them itself (`zh-CN` <-> `zh-Hans`).
The file and the command line always carry the codes above.

Never translated: Dirt Digger, Zirtola, Rags to Riches, Black Fork, Claim 1 (product and map names),
player names, site/save names, and anything from save data. Dev and console text, logs and cvar
names stay English.

## 2. The shared file

```
%LOCALAPPDATA%\Zirtola\settings\language.json
```

```json
{ "version": 1, "locale": "de", "set_by": "user", "updated_at": "2026-12-08T15:04:05Z" }
```

| Field        | Meaning |
| ------------ | ------- |
| `version`    | 1. A reader that sees a higher version still reads `locale`. |
| `locale`     | One of the codes in section 1. |
| `set_by`     | `user`: chosen in the launcher (first start or Settings). `game`: chosen in the game's Settings. Both are a person's own choice and are followed the same way; the field is only there so a support log can say where it came from. |
| `updated_at` | UTC, ISO 8601. Informational. |

- `%LOCALAPPDATA%\Zirtola\` is the folder the launcher already shares with games (`licences\`).
- Written as UTF-8 without a BOM, to a temporary file in the same folder and then renamed over the
  old one, so a reader never sees half a file.
- Readers ignore fields they don't know. A file that is missing, empty, unreadable or has an
  unknown `locale` counts as "no choice yet".
- Nothing else goes in this file. It holds the language only, so the launcher and the game can both
  write it without merging other settings.

## 3. Who reads and writes it

**Launcher**

1. At start it reads the file. With a valid choice it uses it, no questions asked.
2. With no choice yet it shows **Choose your language** before anything else (before sign-in too).
   English is preselected. When the launcher is already signed in and the website's account has a
   language (`locale` in `GET /v1/me`, read-only, added by the website's i18n work) that is one of
   ours, that one is preselected instead. The player still confirms; the launcher then writes the
   file with `set_by: "user"`.
3. Settings > Language changes it at any time, live (no restart), and writes the file.
4. It reads the file again when its window comes back to the front and after a game exits, so a
   change made in the game shows up without a restart.
5. Every game start passes `-culture=<code>` from the file (read just before the start).
6. A local choice always wins over the account's language. The launcher never writes the language
   back to the website.

**Game**

1. `-culture=<code>` on the command line wins for that run (the launcher always passes it; someone
   starting the game by hand can too).
2. Otherwise the file. Otherwise English.
3. Its Settings > Language writes the file with `set_by: "game"`, so the launcher follows. The
   game's own settings don't keep a second copy of the language.
4. English players see no change: with `en`, or no file and no flag, every screen is as before.

## 4. Things the language does not change

- The website's own text inside the launcher (game titles, taglines, descriptions, release notes,
  error messages that come from the website) stays as the website sends it. When the website serves
  translated text it shows up without a launcher change.
- Messages made by the launcher's Rust side (requirement checks, Windows launch advice, the errors a
  player can meet while installing, updating, verifying, uninstalling, signing in and starting a game)
  follow the language: Rust sends a key with them (section 5). What stays English: the logs, the crash
  report's one-line reason sent to the studio, the message boxes shown when the launcher window itself
  can't open (startup.rs: no UI exists yet to translate them), technical detail inside a message
  (Windows' and the network library's own error text, shown as a value), and internal errors a player
  shouldn't meet ("Unknown game.", updater plumbing, the debug-only simulation texts).
- Assistant answers come from the website in English.
- Number and date formats follow the chosen language (1.204,60 g in German).

## 5. Launcher implementation

- `ui/src/i18n/`: `en.ts` is the source dictionary; every other language has its own file with
  every key. `t(key, vars)` is typed by the English keys, so a missing or misspelled key fails the
  type check. Placeholders are `{name}`. Counts use `tn(key, n, vars)` with `key.one`,
  `key.few`, `key.many`, `key.other` as `Intl.PluralRules` asks for each language.
- `ui/src/i18n.test.ts`: every language has every key, no extra keys, the same placeholders as
  English, and the plural forms its rules need.
- `src-tauri/src/language.rs`: reads and writes the file (`get_language`, `set_language`) and
  builds the `-culture=` argument for `launch_game`.
- Rust-side messages: Rust still writes the English text exactly as before (logs and Rust tests read
  it) and adds a `Msg` next to it (`state.rs`): `{ key, vars }`, the key from `en.ts`, each value
  plain text, `{ bytes }` (a size the UI formats in the language) or another `Msg`. They travel as
  `CmdError.msg`, `job-finished`'s `msg`, `prereq-progress`'s `message_msg`, a requirement item's
  `name_msg`, `description_msg`, `found_msg` (parts joined with " · "), `source_msg`, `advice_msg`,
  and the launch advice's `title_msg`, `message_msg`, `steps_msg`. Keys: `rq.*` (prereqs.rs),
  `lh.*` (ue_launch.rs), `err.*`, `job.allIntact`, `job.repaired`.
- The UI shows them with `msgText(msg, english)` / `msgParts` (`ui/src/format.ts`, on `tKnown` in
  `i18n/index.ts`): the translation when the key is known here and every placeholder has a value,
  else the English that came with it, so a launcher whose Rust and UI disagree never shows a raw key.
  `errorMessage()` (`api.ts`) does this for every error.
- Rust tests check that each key's English in `en.ts` says exactly what Rust writes, that every key
  named in the Rust sources is in `en.ts`, and that `en.ts` has no `rq.`/`lh.`/`err.` key nothing
  sends. Changing a Rust message means changing its `en.ts` text (and the other languages) too.
- First start screen: arrow keys, the D-pad and the stick move through the list; Enter or A
  confirms. The heading and button follow the highlighted language, so the screen reads in the
  language being picked.
- Fonts: Segoe UI covers Latin and Cyrillic; Chinese and Japanese use the fonts Windows ships
  (Microsoft YaHei UI, Yu Gothic UI / Meiryo UI), picked through `:lang()` rules on `<html lang>`.
  Nothing is downloaded.

## 6. Game implementation

- `Source/GranitePit/Core/Language.h/.cpp` (`GPLanguage`): the language list, code normalizing
  (`pt_br`, `de-AT`, `zh-Hans` and the like), reading and writing the shared file, and the start
  order (`-culture=`, the file, English). It runs in the module's `StartupModule`, before any
  screen. The editor, commandlets (the text gather) and a dedicated server keep English.
- Inside the engine zh-CN is `zh-Hans` (the folder name of its data); `DefaultGame.ini` maps
  `zh-CN` to it so `-culture=zh-CN` works too.
- Text in code is `LOCTEXT("Key", "English")` inside a `LOCTEXT_NAMESPACE`. A screen's FText
  updates by itself when the language changes; a screen that builds strings once (the settings
  pages) rebuilds after a pick (`GPLanguage::OnChanged()`).
- Dev and console text, logs, cvar names and save data stay English. Product and map names stay
  as they are (Dirt Digger, Zirtola, Rags to Riches, Black Fork, Claim 1).
- Settings > Display > Language lists every language in its own name, changes it live and writes
  the file with `set_by: "game"`. If the file can't be written the language still changes for the
  run and the player is told.
- Text files: `Config/Localization/Game_{Gather,Export,Import,Compile}.ini` and
  `Content/Localization/Game/<culture>/Game.po` (what a translator edits) and `Game.locres` (what the
  game loads). `Tools/loc/loc.ps1 all` gathers new text, keeps every translation made and compiles.
  The gather reads `Source/GranitePit` only (not the map editor).
- Fonts: the game's Slate font (the engine's Roboto) falls back to the engine's own
  `DroidSansFallback` for Chinese and Japanese, which ships in the pak. Nothing is downloaded.
- Packaging: `InternationalizationPreset=All` (the English preset has no data for the other
  languages' numbers and dates) and every culture in `CulturesToStage`.
- Address forms match the launcher: de du, es tú, it tu, pl ty, pt-BR você, tr sen, zh 你;
  fr vous, ru вы, ja polite form.
- Still English (text built in code, not yet LOCTEXT): the Controls page rows, parts of the custom
  rules and Rags to Riches screens and the ledger lines, parts of the multiplayer, shop and
  achievements screens, the demo menu and the HUD. Every LOCTEXT already in the game is translated.

## 7. Adding or changing a string (launcher)

1. Add the English text to `ui/src/i18n/en.ts`.
2. `npm run test:ui` lists the keys each language is missing. Add them to every language file.
3. Keep product names as they are. Keep UI text short: buttons and labels in German and Russian run
   about 30% longer than English, so check the screen.

## 8. Later

- The startup message boxes (startup.rs) could read the language file and carry their own short
  translations; they show before any UI exists.
- Ask the website for the catalogue and release notes in the chosen language.
- The NSIS installer itself stays English; the launcher asks on its first start instead.
