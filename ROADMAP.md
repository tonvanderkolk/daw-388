# ROADMAP - DAW 388

## Fase 1: Scaffold, CI-builds, projectbestanden (0.1.x)
- [x] Cargo workspace met engine, tape, fx, project, ui en app-desktop
- [x] PROJECT.md, ROADMAP.md, CHANGELOG.md, licenties (MIT OR Apache-2.0)
- [x] GitHub Actions-build voor macOS en Windows
- [x] Eerste werkende versie: uitvoerapparaat kiezen, 8 WAV-bestanden laden, synchroon afspelen met PLAY, STOP en RTZ
- [x] `project.json` met een `audio/`-submap opslaan en openen (0.2.0)

## Fase 2: Audio-engine
- [x] Laden en samplerate-conversie op een achtergrondthread (0.4.0)
- [x] Stille klok als er geen apparaat is (0.5.0)
- [x] Herstel na het wegvallen van het apparaat (0.5.0)
- [x] Keuze van samplerate en buffergrootte (0.5.0)
- [x] Transport compleet: RESET, CUE, STC, REPEAT, REW, F FWD, teller in min:sec, pitch/varispeed (0.4.0)
- [x] REPEAT-modus 388 (spoelt terug) of cycle (springt direct terug), per project (0.4.0)

## Fase 3: Opnemen
- [x] Ingangsapparaat kiezen, ingang per spoor, REC FUNCTION per spoor (lampje knippert klaar, brandt tijdens opname) (0.6.0)
- [x] REC, record-ready, punch-in en punch-out zoals op de 388, INSERT, uitpunchen bij het CUE-punt (0.6.0)
- [x] AUTO PUNCH van nulpunt tot CUE-punt, ook herhaald met REPEAT (0.6.0)
- [x] Opnemen naar 24-bit WAV in de projectmap, destructief zoals band maar terug te draaien met Cmd+Z (0.6.0)
- [x] Meeluisteren via DAW 388 of via de interface, latencycompensatie met handmatige fijnafstemming (0.6.0)
- [x] Metronoom: klik, tempo, tap tempo, maatsoort, aftellen, maat en tel in de teller (0.7.0)
- [x] Opnemen met de pitch-knop op VARI (0.23.0)

## Fase 4: Mixer 8:8:2
- [x] Ingangskeuze MIC / LINE / TAPE, trim (0.8.0; voorversterker-karakter in 0.9.0)
- [x] 3-band sweepable EQ (concentrische knoppen) (0.9.0)
- [x] AUX-send met PRE/POST, EFF-send post-fader (0.11.0)
- [x] ASSIGN 1-2, 3-4, 5-6, 7-8 en L-R, busrouting (0.8.0)
- [x] MONITOR-sectie met de omschakellogica van de 388, MON PGM/CUE, MONO (0.8.0)
- [x] Eenvoudige stand naast de 388-routering, met AUTO per kanaal (0.10.0)
- [x] SOLO per spoor, alleen voor wat je hoort (0.10.1)
- [x] Master-sectie: MONITOR/PHONES, AUX- en EFF-masters naar interface-uitgangen, STEREO/AUX/EFF, METER, STEREO MASTER (0.11.0; EFFECT RTN in fase 6)
- [x] Signaalroute controleren met het blokschema uit de handleiding (0.23.2: alles klopt, op de TRK-meters na; die volgen nu de MONITOR)
- [x] LINK: sporenparen als stereo (0.34.0)
- [x] Bounce Setup: de routing voor pingpong in één keer (0.35.0)
- [x] TO PGM: galm en echo op de band via de bussen (0.35.0)
- [x] OL op de STEREO MASTER en de piek van een export (0.35.0)
- [x] Mixdown deck: de eindmix live opnemen op 1/4", cassette of digitaal (0.36.0)
- [x] MIDI learn met pickup en terugmelding: faders, PAN, MUTE, SOLO, STEREO MASTER en transport (0.37.0)
- [x] Menu's op 13 punt, de maat van macOS, los van de zoom; de vensters iets groter (0.37.1)
- [x] Schilderstape met de spoornamen in stifthandschrift, de console gecentreerd en zoomstappen van 2% (0.38.0)
- [x] Tooltips uit te zetten in Settings; Bounce Setup en Export op de hoogte van hun inhoud (0.38.1)
- [x] MP3-export voor de stereo bounce en SAVE (LAME, 320 kbps) (0.39.0)
- [x] Automatisch installeren van een nieuwe versie op de Mac, met controle van handtekening en notarisatie (0.39.0)
- [ ] Automatisch installeren op Windows: vraagt een eigen handtekening op de releases (de app is daar niet ondertekend) en eerst meer gebruik van de Windows-versie
- [ ] Grotere labels op de console zelf: lastig op het vaste raster, eventueel als keuze in View
- [ ] Mackie Control (X-Touch One, BCF2000 in MCU-stand), zonder leren
- [ ] MIDI learn voor AUX, EFF, EQ, TRIM, de effecten en de MONITOR-sectie
- [ ] Knippen en plakken op de mastertape: de beste stukken van mixen aan elkaar, stiltes tussen nummers

## Fase 5: Bewerken
- [x] Niet-destructieve regio's: verschuiven, knippen, kopiëren, plakken, splitsen (0.17.0 en 0.18.0)
- [x] Undo (maximaal 10 stappen) (0.17.0, met redo)
- [x] Bewerken op een gekoppeld paar gaat op beide sporen (0.34.0)
- [x] Ping-pong bounce naar een vrij spoor (0.8.0: in de 388-stand via ASSIGN en de bussen, zie PROJECT.md)

## Fase 6: Effecten en tape-model
- [x] Plate reverb (aux) en tape echo (eff), met EFFECT RTN (0.12.0)
- [x] Tape-model 388 (0.13.0): 3¾, 7½ en 15 IPS, tapesoorten 456-, 250- en 911-stijl
- [x] Saturatie, wow en flutter, ruis, crosstalk (0.13.0; varispeed is de pitch-knop sinds fase 2)
- [x] Schakelaar Clean / 388 (0.13.0)
- [x] dbx per groep, met het ademen van de ruis (0.14.0)

## Fase 7: Export, import, autosave
- [x] Stereo bounce en stems, verwerkingsopties, WAV/AIFF, 16/24/32-bit float, 44,1/48/96 kHz (0.15.0)
- [x] Import van andere formaten (symphonia): AIFF sinds 0.2.1, FLAC en MP3 sinds 0.16.0
- [x] Autosave met visuele bevestiging, backups (0.2.0)

## Fase 8: Vintage UI-skin volgens A2
- [x] Meterbrug met VU-meters, bandrecorder met spoelen, houten omlijsting (0.19.0)
- [x] Bewerkingspaneel met 8 sporen en tijdlijn (0.18.0; de vintage vormgeving volgt)
- [x] Twee weergaven: MIXER en SPOREN, met volume en pan per spoor (0.19.0)
- [x] Toetsen zoals op de 388 (0.20.0)
- [x] Kanaalstrips en masters in vintage vorm (0.21.0)
- [x] Kopregel, vensters voor tape-instellingen, export en settings, LED-displays (0.22.0)

## Fase 9: Browserversie (WASM)
- [ ] WebAudio-koppeling, lite-versie met cross-origin isolation

## Fase 10: Delen
- [x] macOS-app-bundel met icoon, en het projectpakket `.daw388` aangemeld in de Info.plist (`LSTypeIsPackage`), zodat de Finder een project als één document toont (0.25.0)
- [x] Releases via GitHub: universal DMG voor macOS, ZIP voor Windows, met icoon (0.25.0)
- [x] Help-menu met About en een korte gids in de app (0.26.0)
- [x] Compacte console voor lage schermen zoals laptops van 1920 bij 1080 (0.28.0)
- [x] Gebruikershandleiding als PDF bij de app en de release, te openen via Help (0.29.0)
- [x] Donatielink naar Buy Me a Coffee in de app, de README en op GitHub (0.30.0)
- [x] Signing en notarization (macOS): ondertekenen met een Developer ID-certificaat (hardened runtime) en notariseren met `notarytool` en `stapler` in GitHub Actions, met de certificaten als secrets (`packaging/macos/SIGNING.md`); de installatie-uitleg is ingekort
- [ ] Testen op een andere Mac en breder op Windows: Windows werkt in de praktijk (opnames voor een koor met een Volt 2 via WASAPI: geen tikjes, de sporen lopen synchroon). Nog te doen: een tweede Mac (ook Intel) en een paar testers
- [ ] Windows ondertekenen: Microsoft Trusted Signing (Azure, ongeveer 10 dollar per maand) in dezelfde workflow, zodat SmartScreen niet meer waarschuwt
- [x] Logbestand bij een crash: het log in `logs/daw388.log` naast de instellingen (met `daw388.old.log`), een crashrapport bij een panic en bij de volgende start de vraag om het per e-mail te sturen; Help, Show Log Folder (spec in `docs/superpowers/specs/2026-11-26-crashlog-design.md`)
- [ ] Updates in de app installeren: bij een nieuwe release een knop Install and Restart in plaats van alleen een link. De app downloadt de DMG of ZIP van GitHub met een voortgangsbalk, controleert een SHA-256 bij de release en op macOS de handtekening en notarisatie met de eigen Team ID, vraagt om op te slaan en laat een klein hulpproces de app vervangen en opnieuw starten. Altijd met een klik, nooit automatisch midden in een sessie. Zelf bouwen in Rust (niet Sparkle) zodat Mac en Windows hetzelfde werken; zonder schrijfrechten op de app terug naar de huidige melding. Werkt pas vanaf de versie die het heeft
- [ ] Mac App Store: mogelijk, maar vraagt de sandbox (security-scoped bookmarks voor projecten, recente bestanden en slepen), een versie zonder updatecontrole en waarschijnlijk zonder donatielink; eerst afwegen
- [ ] Windows: ASIO-ondersteuning voor lage vertraging met audio-interfaces (cpal-feature `asio`, vraagt de ASIO SDK bij het bouwen)
- [ ] Windows op ARM: een eigen `aarch64-pc-windows-msvc`-build (nu via x64-emulatie, niet getest)
- [x] Repository openbaar gemaakt (31-10-2026)
- [x] Controleren op updates (0.31.0): bij het starten op de achtergrond (hooguit één keer per dag, uit te zetten in Settings) de laatste release opvragen bij de GitHub-API (`releases/latest`) en vergelijken met de eigen versie. Is er een nieuwere, dan een melding in de statusregel en een item in Help dat de releasepagina opent; daarnaast Help, Check for Updates.... Geen automatische installatie (de app is niet ondertekend). Vraagt een kleine HTTP-bibliotheek (`ureq`); ook in de handleiding vermelden
- [x] Een project openen door erop te dubbelklikken in de Finder (0.31.1): de app-delegate van winit krijgt zelf `application:openURLs:`
- [x] Opslaan-vraag bij afmelden, herstarten en Stop in het Dock-menu op macOS (0.32.0): de app-delegate van winit krijgt `applicationShouldTerminate:`
- [x] Undo van 10 naar 50 stappen (0.32.0)
- [x] Bestanden uit de Finder op het spoor en de tijd onder de muis, met een kader tijdens het slepen (0.32.0, macOS)
- [x] Pre-roll bij AUTO PUNCH: 1, 2 of 4 seconden voor het nulpunt, ook bij elke doorgang met REPEAT (0.32.0)
- [x] Trillend beeld bij sommige venstergroottes opgelost: de zoom houdt zijn stap vast binnen 1% (0.32.1)
- [x] Authentiekere faders en knoppen: streepjes, het gearceerde vak bij 0 dB, geribbelde kapjes en een schaal rond elke knop; de teller uitgelijnd met het tapevenster (0.33.0)
- [ ] Windows: de opslaan-vraag bij afmelden of afsluiten van Windows. winit beantwoordt `WM_QUERYENDSESSION` niet, dus de app stopt dan zonder vraag (autosave beperkt het verlies tot 30 seconden). Aanpak: het venster subclassen, bij niet-opgeslagen wijzigingen `FALSE` teruggeven met `ShutdownBlockReasonCreate` en de vraag tonen. Alleen als het nodig blijkt; vraagt een test op een Windows-pc

## Overwegingen voor later
- [ ] Demoproject in de download (DMG en ZIP): een kort nummer op acht sporen om meteen te horen wat tape, EQ en effecten doen, ook bruikbaar voor video's en berichten. Rechtenvrij of eigen materiaal
- [ ] Afstandsbediening op een telefoon of tablet: de app draait (alleen als je het aanzet) een kleine webserver op het lokale netwerk en toont een QR-code met het adres en een geheime sleutel. De pagina in Safari of Chrome heeft het transport (REW, F FWD, STOP, PLAY, REC), de teller, REC FUNCTION per spoor en eventueel undo van de laatste take; geen faders, pan of mixer. Let op: de firewall van macOS en Windows vraagt om toestemming. Eerst de details uitwerken
- [ ] 16 sporen als keuze per project (8 blijft de standaard, zodat de 388 de 388 blijft). Engine en tape-model rekenen met `TRACKS` en schalen grotendeels mee; het werk zit in de console (te breed voor 16 strips: een bankschakelaar 1-8 en 9-16, ook voor de meterbrug en de MONITOR-sectie), de 388-routering (8 bussen: bus N naar spoor N en N+8, zoals een 8-bus console aan een 16-sporen recorder), de dbx-groepen (vier in plaats van twee), crosstalk, "Load 8 audio files", de TRACKS-weergave, de compacte console, het projectformaat (oude projecten openen als 8 sporen), tests en de handleiding. Ruwweg zoveel werk als de compacte console en de regio's samen
