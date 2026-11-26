# Logbestand en crashrapport (ontwerp)

Datum: 26-11-2026. Roadmap: Fase 10, "Logbestand bij een crash".

## Doel

Als DAW 388 bij een gebruiker crasht, is er nu geen spoor: `env_logger` schrijft naar stderr, wat
in een app uit de Finder of het startmenu verdwijnt, en er is geen panic-hook. Na dit werk:

- schrijft de app zijn log naar een bestand;
- legt een panic een rapport vast met versie, systeem, de fout en de laatste logregels;
- vraagt de app bij de volgende start of de gebruiker het rapport per e-mail wil sturen.

Er gaat nooit iets vanzelf weg: alleen de knop Send by E-mail opent een bericht, dat de gebruiker
zelf verstuurt.

## Buiten de scope

- Harde crashes buiten Rust (een segfault in een audiodriver, een abort zonder panic). Daarvan
  blijft alleen het log van die sessie over, in `daw388.old.log` na de volgende start.
- Vastlopers (de app reageert niet maar crasht niet).
- Automatisch versturen, een eigen server of een crashdienst.
- Symbolen bij de release. Op macOS bevat de backtrace functienamen (door `lto = "thin"` met
  ontbrekende frames), op Windows zonder PDB vrijwel alleen `<unknown>`. De regel `Location` (bestand,
  regel en kolom van de panic) is op beide altijd exact en is voor de meeste fouten genoeg. Een PDB
  in de ZIP kan later als het nodig blijkt.

## 1. Logging naar een bestand

Nieuwe module `crates/app-desktop/src/logging.rs`, vervangt `env_logger::Builder...init()` in
`main`.

- Een eigen `log::Log` die een `env_logger::Logger` omwikkelt, gebouwd met
  `env_logger::Builder::from_env(Env::default().default_filter_or("info,symphonia=warn")).build()`.
  Het filter komt van die logger (`inner.matches(record)`), en `init` zet
  `log::set_max_level(inner.filter())`; zonder dat logt er niets.
- Elke regel: `2026-11-26 14:30:12 INFO  [thread] module: bericht` (lokale tijd met `chrono`, dat
  al in de workspace zit). De thuismap wordt bij het opmaken al vervangen door `~` (zie 2.3), zodat
  het bestand en de ringbuffer schoon zijn.
- Drie bestemmingen:
  1. stderr, zoals nu;
  2. `<config>/DAW 388/logs/daw388.log`;
  3. een ringbuffer met de laatste 200 regels, voor het rapport.
- Herhaling: dezelfde regel direct achter elkaar wordt één keer geschreven, gevolgd door
  "(repeated N times)" zodra er een andere regel komt. Zo loopt het bestand niet vol met dezelfde
  stream-fout uit `audio.rs`.
- Rotatie: bij de start wordt een bestaand log hernoemd naar `daw388.old.log` (een oudere `.old`
  vervalt). Wordt het log tijdens een lange sessie groter dan 1 MB, dan gebeurt hetzelfde midden in
  de sessie, zodat het laatste stuk altijd bewaard blijft.
- Twee instanties of geen rechten: lukt het hernoemen of openen niet (op Windows is het bestand open
  in een andere instantie), dan logt deze instantie alleen naar stderr en het geheugen. Logging laat
  de app nooit stoppen.
- Locks: de logger gebruikt `lock().unwrap_or_else(|e| e.into_inner())`, zodat een poisoned mutex
  na een panic het loggen niet stopt.
- Bij de start één regel met versie, systeem en processor, zodat elk log daarmee begint.

`<config>` is `dirs::config_dir()`, dezelfde map als `settings.json`
(`~/Library/Application Support` op macOS, `%APPDATA%` op Windows).

## 2. Het crashrapport

Nieuwe module `crates/app-desktop/src/crash.rs`.

### 2.1 Volgorde in `main`

1. `logging::init()` (geeft de map `logs` terug, of `None`);
2. de systeemomschrijving bepalen (2.4) en loggen;
3. `crash::install(logs_dir, system)`;
4. `eframe::run_native(...)`.

### 2.2 De hook

`install` zet met `std::panic::set_hook` een hook die eerst het rapport schrijft en daarna de
vorige hook aanroept, zodat de melding op stderr blijft zoals nu. De hook:

- roept nooit `log::` aan;
- leest de ringbuffer met `try_lock`; bij `WouldBlock` (de panic viel midden in het loggen) komt er
  een rapport zonder logregels, bij `Poisoned` wordt de buffer toch gelezen (`into_inner`);
- voegt met `try_lock` op de bestandshandle één regel `PANIC ...` toe aan `daw388.log`;
- maakt de backtrace met `std::backtrace::Backtrace::force_capture()` (los van `RUST_BACKTRACE`);
- negeert alle fouten bij het schrijven en panickt zelf niet;
- schrijft `logs/crash-2026-11-26-143012.txt`:

  ```
  DAW 388 crash report
  Version: 0.39.0
  System: macOS 15.1 (aarch64)
  Time: 2026-11-26 14:30:12 +01:00
  Thread: <unnamed>
  Panic: index out of bounds: the len is 8 but the index is 8
  Location: crates/engine/src/mixer.rs:412:17

  Backtrace:
  ...

  Last log lines:
  ...
  ```

- houdt de 10 nieuwste rapporten in de map en haalt oudere weg.

De tekst komt uit een pure functie `format_report(info: &ReportInfo) -> String`, los te testen.

Wat er niet in staat: audio, instellingen of andere bestanden. Projectnamen alleen voor zover ze al
in de logregels staan.

### 2.3 De thuismap wordt `~`

Eén functie `anonymize(text, home)` die alle vormen van de thuismap vervangt door `~`, zonder op
hoofdletters te letten: het gewone pad, met `/` en met `\`, en op Windows ook met `\\?\` ervoor. De
OneDrive-map ligt onder de thuismap en valt daar dus onder. Gebruikt bij het opmaken van logregels
en voor de melding en de backtrace in het rapport.

### 2.4 De systeemomschrijving

Bepaald bij de start, nooit in de hook:

- macOS: `sw_vers -productVersion`, dus `macOS 15.1 (aarch64)`;
- Windows: `cmd /C ver` met `creation_flags(0x08000000)` (CREATE_NO_WINDOW, geen flitsend
  consolevenster), daaruit het eerste getal `\d+\.\d+\.\d+` (de uitvoer is vertaald). Bouw 22000 of
  hoger is Windows 11, anders Windows 10: `Windows 11 (10.0.22631, x86_64)`;
- lukt het niet, dan alleen het besturingssysteem en de processor (`std::env::consts`).

## 3. Bij de volgende start

`DawApp::new` vraagt naast `startup_update_check()` het nieuwste rapport op met
`platform.pending_crash()`. Is de bestandsnaam anders dan `preferences.crash_seen`, dan komt het in
een veld `crash_offer` en toont de app een venster met `skin::paper::paper_modal`,
`primary_button` en `plain_button`, zoals `installed_dialog`. Staat er al een ander modaal venster
open (de opslaan-vraag, het installatievenster), dan wacht het crashvenster tot dat dicht is.

Tekst (Engels):

> **DAW 388 ran into a problem last time**
>
> A report was saved. Sending it helps fix the problem. It contains the version, your system and
> the last messages, no audio or project contents.
>
> app-support@webdesignplus.nl
>
> [Send by E-mail]   [Show Report]   [Not Now]

De neutrale titel past ook bij een panic in een thread die de app niet stopte (op Windows de
loader, de recorder of de audio-thread van WASAPI). Het adres staat als selecteerbare tekst in het
venster voor wie geen mailprogramma heeft.

- **Send by E-mail** opent
  `mailto:app-support@webdesignplus.nl?subject=...&body=...` met `open_url` en toont de map `logs`
  met `reveal`, zodat het rapport erbij slepen één beweging is. Onderwerp:
  "DAW 388 <versie> crash report". Body: de kopregels van het rapport (versie, systeem, tijd,
  thread, melding, plek), daarna "Please attach the full report: <pad met ~>".
  Codering: alles behalve `A-Za-z0-9-._~` wordt `%XX` (UTF-8), dus spaties `%20` en geen `+`,
  regeleinden `%0D%0A`, ook komma's. De hele URL blijft onder 1800 tekens; de melding wordt zo
  nodig ingekort met "...".
- **Show Report** opent het rapport zelf in de teksteditor (`reveal(file)` doet dat al).
- **Not Now** sluit het venster.
- Elke knop, en het sluiten van het venster, zet `preferences.crash_seen` op de bestandsnaam en
  slaat de voorkeuren op. Zo komt alleen de laatste crash in beeld en komt dezelfde vraag niet
  terug.

## 4. Help-menu

Nieuw item **Show Log Folder** onder Help, dat de map `logs` toont (`reveal`). Voor problemen
zonder crash (geen geluid, MIDI niet gevonden): de gebruiker kan `daw388.log` meesturen.

## 5. Aansluiting op de UI

De `Platform`-trait in `crates/ui/src/lib.rs` krijgt:

```rust
/// The newest crash report in the logs folder, seen or not.
fn pending_crash(&mut self) -> Option<CrashReport> { None }
/// The folder with the log and the crash reports.
fn logs_dir(&self) -> Option<PathBuf> { None }
```

`CrashReport` (in `ui`): het pad, de bestandsnaam en de kopregels. De voorkeuren krijgen
`crash_seen: Option<String>` (met `#[serde(default)]`, zodat oude `settings.json`-bestanden blijven
werken). De mailto-URL wordt in `ui` gebouwd (pure functie, getest). Zo is het venster te testen met
`FakePlatform`.

## 6. Tests

- `format_report`: alle velden, de kop, geen logregels als de buffer bezet is.
- `anonymize`: macOS-pad, Windows-pad met `\` en `/`, `\\?\`, andere hoofdletters, niets
  vervangen zonder thuismap.
- Logger: het filter werkt (een `debug`-regel valt weg bij `info`), de ringbuffer houdt de laatste
  200 regels, herhaalde regels worden samengevat.
- Rotatie: een bestaand log wordt `.old` bij de start en boven 1 MB; mislukt het hernoemen, dan
  geen bestand maar wel geheugen.
- Opruimen: van 12 rapporten blijven de 10 nieuwste.
- Windows-versie: het getal uit Engelse en Nederlandse `ver`-uitvoer, 10 en 11.
- Mailto: correcte codering (spaties, regeleinden, `&`, `#`, `,`, niet-ASCII), onder de 1800
  tekens, een lange melding ingekort.
- UI met `FakePlatform`: het venster verschijnt bij een nieuw rapport en niet bij een gezien
  rapport, het wacht op een ander modaal venster, elke knop zet `crash_seen`, Send by E-mail opent
  een `mailto:` en toont de map, Show Log Folder toont de map.

Met de hand: een tijdelijke panic via een omgevingsvariabele `DAW388_TEST_PANIC` die alleen in
debug-builds werkt, zowel in de UI-thread als in een andere thread, op macOS en Windows: rapport
aanwezig, venster bij de volgende start, mailprogramma opent met het bericht.

## 7. Documentatie

- Handleiding: een korte paragraaf "If DAW 388 crashes" (wat er bewaard wordt, waar, wat er wel en
  niet in staat, Help, Show Log Folder).
- CHANGELOG, ROADMAP (punt afvinken), PROJECT.md (modules `logging.rs` en `crash.rs`, de map
  `logs`).
