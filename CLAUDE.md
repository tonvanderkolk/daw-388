# CLAUDE.md - DAW 388

> Het projectgeheugen voor Claude. Lees het aan het begin van elke sessie, samen met PROJECT.md.

## Projectbeschrijving
Een eenvoudige standalone 8-sporen DAW naar het model van de Tascam 388 (Studio 8): opnemen, mixen op een 8:8:2-mixer met tape-karakter en exporteren. Een hobbyproject van Ton van der Kolk, gratis en open source, met een donatielink naar Buy Me a Coffee (`tvdk71`). De scope staat in HANDOVER.md, de techniek in PROJECT.md.

## Technische stack
- Rust (stable, edition 2024), Cargo workspace: `engine`, `tape`, `fx`, `project`, `ui`, `app-desktop`
- egui / eframe 0.37, cpal 0.18 (CoreAudio, WASAPI), rtrb, hound, symphonia, rubato
- Builds en releases: GitHub Actions (`.github/workflows/build.yml`), verpakken in `packaging/`
- Cargo staat niet op het PATH: `export PATH="$(brew --prefix rustup)/bin:$PATH"`

## Mappenstructuur
- `crates/`: de workspace (de UI met de skin in `crates/ui/src/skin/`)
- `packaging/`: het icoon, de macOS-bundel (`macos/bundle.sh`, `Info.plist`), het Windows-icoon en `manual.sh` (de handleiding als PDF)
- `docs/manual/`: de gebruikershandleiding (Engels, HTML); bij elke nieuwe functie bijwerken
- `docs/superpowers/`: specs en plannen per versie
- `design/ref/` en de oude mockups in `design/`: handleiding, foto's en ontwerpen, niet in de repo (alleen het routeringsschema staat erin)
- `logs/`: synclogs

## Conventies en afspraken
- De UI is Engels; code en commentaar Engels; documentatie (CHANGELOG, ROADMAP, PROJECT.md) Nederlands
- Geen komma voor en, of, noch; geen em dash of en dash
- Voor elke commit: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`
- Ton test zelf in de app; committen en pushen alleen na zijn "commit en push"
- Elke versie: CHANGELOG, ROADMAP, PROJECT.md en de versie in Cargo.toml bijwerken
- De repository is openbaar: geen persoonlijke gegevens in bestanden of logs, commits met het noreply-adres van GitHub
- Een release maak je met een label `v*`; dat bouwt de DMG en de ZIP en zet ze in een GitHub Release

## Belangrijke beslissingen
- Twee weergaven, MIXER en TRACKS (Tab wisselt): de mixer staat altijd in zijn geheel in beeld. Voor lage schermen is er de compacte console (View), zonder EQ, AUX en effecten
- De console staat op een vast raster met banden, zoals de echte 388
- Opnemen op VARI mag; de snelheid ligt vast per opname
- Een project is een pakket `Naam.daw388`; oudere mappen blijven werken. Ongebruikte opnames gaan bij het verlaten naar de prullenbak, nooit direct weg
- Geen productnamen van TASCAM als eigen naam (dus 8-TRACK, niet STUDIO 8); de 388 noemen als voorbeeld mag, met de disclaimer
- macOS: ondertekend met een Developer ID en genotariseerd in GitHub Actions (secrets, zie `packaging/macos/SIGNING.md`); versies tot en met 0.38.0 niet. Windows is niet ondertekend
- Alleen macOS en Windows: de browserversie (Fase 9) is geschrapt. Windows wordt niet ondertekend (geen betaalde dienst)

## Huidige status
Versie 0.40.0: MIDI learn voor de hele console (alle knoppen en toetsen met twee standen, eindeloze knoppen met Knob Type; `crates/ui/src/midi_targets.rs`, nieuwe koppelingen in `midi_console` in `settings.json`) en een logbestand met crashrapport. Sinds 0.39.0: MP3-export (320 kbps, LAME) voor de stereo bounce en SAVE; op de Mac installeert de app een nieuwe versie zelf (Help, Install DAW 388 ..., met controle van handtekening, Team ID en notarisatie; `app-desktop/src/install.rs`). Sinds 0.38.1: tooltips zijn uit te zetten in Settings en Bounce Setup en Export zijn zo hoog als hun inhoud en de macOS-app is voor het eerst ondertekend en genotariseerd. Sinds 0.38.0: de spoornamen staan op een strook schilderstape in stifthandschrift, de console staat in het midden en eindigt onder de tape, de zoom gaat in stappen van 2%, de vensters passen op hun inhoud en PRINT in het mixdown deck is een gewone donkere toets. Sinds 0.37.1: de menu's staan op 13 punt (de maat van macOS) los van de zoom, de vensters iets groter. Sinds 0.37.0: MIDI learn (rechtsklik, MIDI Learn) voor de faders, PAN, MUTE, SOLO, de STEREO MASTER, PITCH en PLAY, STOP, REC en RTZ, met pickup en terugmelding voor motorfaders; `crates/ui/src/midi.rs` en `crates/app-desktop/src/midi.rs` (midir), koppelingen in `settings.json` (spec in `docs/superpowers/specs/2026-11-05-midi-learn-design.md`). Sinds 0.36.0: het mixdown deck onder het transport (View, Mixdown Deck... in de compacte console): MIX REC neemt de STEREO MASTER live op via 1/4" 15 IPS, CASSETTE of DIRECT, met een schone kopie als CLEAN aan staat; de mixen staan in `mixes/` en in `project.json`, met afspelen, SAVE, PRINT en weghalen (undo); de export kent Through (spec in `docs/superpowers/specs/2026-11-05-mixdown-deck-design.md`). Sinds 0.35.0: Bounce Setup (Edit, Bounce Setup... of de toets BOUNCE): bronnen en een doel kiezen zet de 388-routing voor een live mix in één keer, met TO PGM bij EFFECT RTN zodat galm en echo mee de band op gaan, plus een OL-lampje op de STEREO MASTER en de piek van een export in het exportvenster (spec in `docs/superpowers/specs/2026-11-04-link-en-bounce-setup-design.md`). Sinds 0.34.0: LINK per sporenpaar (1-2, 3-4, 5-6, 7-8): fader, toetsen, kanaal en MONITOR gelijk, PAN gespiegeld, bewerken op beide sporen; een stereo-import koppelt het paar. Sinds 0.33.0: faders en knoppen lijken meer op die van de 388 (streepjes, het gearceerde vak bij 0 dB, geribbelde kapjes, een schaal rond elke knop) en de teller staat in één lijn met het tapevenster. Sinds 0.32.1: het beeld trilt niet meer bij sommige venstergroottes. Sinds 0.32.0: op macOS vragen afmelden, herstarten en Stop in het Dock eerst om op te slaan; undo gaat 50 stappen terug; bestanden uit de Finder komen op het spoor en de tijd onder de muis; AUTO PUNCH heeft een pre-roll. Sinds 0.31.1: een project opent met een dubbelklik in de Finder. Sinds 0.31.0: de app controleert bij het starten (hooguit één keer per dag, uit te zetten in Settings) of er een nieuwere release op GitHub staat en meldt die; Help, Check for Updates... doet het met de hand. Sinds 0.30.0: M, S en R in TRACKS, ongebruikte opnames naar de prullenbak en een donatielink. Release v0.40.0 staat op GitHub met de DMG, de ZIP en de handleiding.

## Actieve branch
main

## Laatste sync
28-11-2026 18:08

## Bekende issues / openstaande punten
- Nog niet getest op een andere Mac. Windows werkt in de praktijk: opnames voor een koor met een Volt 2 via WASAPI, zonder tikjes en met sporen die goed synchroon lopen
- Windows: geen ASIO, geen eigen ARM-build
- Windows: afmelden of afsluiten van Windows slaat de opslaan-vraag over, en gesleepte bestanden gaan naar het laatst aangeklikte spoor (staat op de roadmap)
