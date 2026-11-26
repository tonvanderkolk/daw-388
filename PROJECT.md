# PROJECT - DAW 388

Versie: 0.39.0
Laatst bijgewerkt: 19-11-2026

## Doel

Een eenvoudige standalone 8-sporen DAW naar het model van de Tascam 388: opnemen via een audio-interface of de ingebouwde audio, mixen op een 8:8:2-mixer met tape-karakter en exporteren als stereo bounce of losse sporen. De volledige functionele scope en de genomen besluiten staan in [HANDOVER.md](HANDOVER.md).

## Tech stack

- Rust (stable, edition 2024), Cargo workspace
- Audio I/O: `cpal` 0.18 (CoreAudio op macOS, WASAPI op Windows)
- UI: `egui` / `eframe` 0.37
- Audiobestanden: `hound` (WAV) en `symphonia` (AIFF en AIFF-C)
- Realtime-communicatie: `rtrb` (lock-free ringbuffer)
- Bestandsdialogen: `rfd`
- Builds: GitHub Actions. Bij elke push een controle op Windows (opmaak, Clippy, tests). Bij een versielabel `v*` of handmatig: een universal macOS-app (Apple Silicon en Intel via `lipo`) in een DMG (`packaging/macos/bundle.sh`, met `Info.plist`, `AppIcon.icns` en een ad-hoc-handtekening) en een Windows-ZIP met `DAW 388.exe` (icoon via `crates/app-desktop/build.rs` en `winresource`). Bij een versielabel komen beide in een GitHub Release, samen met de handleiding als PDF. De handleiding (Engels) staat in `docs/manual/manual.html`; `packaging/manual.sh` drukt hem met headless Chrome af als PDF en vult de versie in. Die PDF gaat in de app (`Contents/Resources` op macOS, naast `DAW 388.exe` op Windows), in de DMG en in de ZIP; Help, User manual (PDF) opent hem via `Platform::manual`. Het icoon tekent `packaging/make_icon.py`; `packaging/make_icons.sh` maakt er de .icns en .ico van. De Info.plist meldt het pakket `.daw388` aan, zodat de Finder een project als één document toont. Een project opent met een dubbelklik in de Finder (of Open With, of slepen op het Dock-icoon): macOS stuurt dan `application:openURLs:` naar de app-delegate. Die delegate is van winit en kent de methode niet; `crates/app-desktop/src/open_documents.rs` voegt hem toe zodra `NSApplicationWillFinishLaunchingNotification` komt (de delegate bestaat dan, het open-bericht van een koude start nog niet). De paden gaan in een wachtrij die de UI elk frame leest (`DawApp::open_documents`); een project vraagt eerst om niet-opgeslagen wijzigingen, net als File, Open. Dit is de enige plek met `unsafe` code: de app-desktop-crate heeft daarom `unsafe_code = "deny"` in plaats van het `forbid` van de workspace.

## Workspace

| Crate | Map | Taak |
|---|---|---|
| `daw388-engine` | `crates/engine` | Transport, 8 sporen en stereomix, pieken en energie per meterpunt. Platformonafhankelijk, geen allocaties of locks in de audiothread |
| `daw388-tape` | `crates/tape` | Tape-model bij afspelen (acht sporen tegelijk), met dbx |
| `daw388-fx` | `crates/fx` | Plate reverb en tape echo: buffers bij het aanmaken, geen allocaties in `process` |
| `daw388-project` | `crates/project` | Import van WAV (hound) en AIFF, FLAC en MP3 (symphonia, `decode.rs`; het formaat volgt uit de eerste bytes) naar mono, samplerate-conversie, de projectmap (`project.json`, `audio/`, `backups/`; sinds 0.24.0 een pakket `Naam.daw388`, oudere mappen zonder extensie blijven werken), de exportbestanden (`export.rs`: `rubato`-resampler, WAV- en AIFF-schrijvers, dither), het regiomodel (`regions.rs`), het uitrekenen van een spoor (`render.rs`) en golfvorm-overzichten (`peaks.rs`) |
| `daw388-ui` | `crates/ui` | egui-interface, praat met het platform via de `Platform`-trait. De console (strips in vaste vlakken op een vast raster en de twee master-kolommen) staat in `console.rs`. De vintage skin staat in `skin/`: palet, lettertype (IBM Plex), VU-meters, spoelen, meeschalen en de toetsen en de schuifschakelaar (`keys.rs`) |
| `daw388` | `crates/app-desktop` | Desktop-entrypoint: cpal-uitvoer, bestandsdialogen en het eframe-venster |

## Architectuur

- De UI-thread bezit een `EngineHandle`, de audio-callback bezit de `Engine`.
- Commando's (PLAY, STOP, locate, spoor laden, kanaal, monitor, mixer, master) gaan via een lock-free ringbuffer naar de audiothread.
- Positie, afspeelstatus en meters komen terug via atomics. Per kanaal meet de engine pieken en energie na TRIM en EQ (voor de fader) en na fader en mute; per spoor meet hij pieken en energie van wat de MONITOR hoort. In de 388-stand tonen de TRK-meters in de brug dat laatste, zoals de TRK/PGM-meters van de 388 (blokschema, pagina 47 van de handleiding): de bus naar het spoor of de band. In de eenvoudige stand tonen ze het kanaal, voor of na de fader (TRACK METERS PRE/POST, alleen in die stand). Het PEAK-lampje van een meter brandt bij de piek van zijn eigen bron boven ongeveer -0,5 dBFS, zoals de PEAK IND van de 388 bij +8 dBV; het OL-lampje bij TRIM blijft het kanaal na de EQ boven -3 dBFS. Het OL-lampje bij de STEREO MASTER brandt 2 s als de stereomix (na de master en MONO) boven 0 dBFS komt, wat METER ook toont. Een export meet de hoogste sample over al zijn bestanden (voor de omzetting naar de bitdiepte) en het exportvenster toont die piek; er zit geen limiter op de master, net als op de 388.
- Sporenbuffers die de engine loslaat gaan via een tweede ringbuffer terug naar de UI-thread en worden daar vrijgegeven. Er wordt dus nooit geheugen vrijgegeven in de audiothread.
- De engine kent geen audioapparaten. `app-desktop` roept `Engine::render` aan vanuit de cpal-callback; een latere browserversie doet hetzelfde vanuit WebAudio.
- Bij het wisselen van apparaat bouwt de app een nieuwe engine op de samplerate van het apparaat en stuurt de sporen (opnieuw geconverteerd), mixinstellingen en positie opnieuw.
- Sporen zijn mono, zoals op de 388. Een stereobestand importeren zet links op het spoor en rechts op het volgende (zie Laden); waar dat niet kan, wordt het gemiddeld naar mono.
- Een spoor bestaat uit regio's: een stuk van een bron (een audiobestand) op een plek op de band, gesorteerd en zonder overlap. Wat op een plek komt, vervangt wat er lag; de bron blijft, dus een rand is terug te halen. De bewerkingen zijn pure functies in `regions.rs`, zodat undo de oude lijst kan bewaren.
- De engine kent geen regio's. Na elke wijziging rekent de UI het spoor op de achtergrond uit tot één buffer (`render.rs`: stilte tussen regio's, een fade van 3 ms aan een vrije rand, een crossfade van 3 ms waar twee regio's elkaar raken, niets waar een regio zijn bron naadloos voortzet) en stuurt die met `SetTrack`. De bronnen staan in een gedeelde tabel (`crates/ui/src/sources.rs`), elk één keer gedecodeerd en één keer omgezet naar de samplerate van de engine.
- De SPOREN-weergave (`crates/ui/src/drawer.rs`) tekent met de egui-painter en zet muis en toetsen om in bewerkingen (`edit.rs`), elk één undo-stap op basis van de pure functies in `regions.rs`. De tijd-as, het raster, vastklikken en wat onder de muis ligt staan los in `timeline.rs`.
- Undo en redo (`crates/ui/src/history.rs`): 50 stappen voor alles wat de inhoud van de sporen verandert. Een stap bewaart de regio's van de sporen die hij raakte; de bronnen worden gedeeld.
- Het formaat van een audiobestand wordt herkend aan de eerste bytes (`RIFF` of `FORM`), niet aan de extensie.

## Projectmap

```
Mijn liedje/
├── project.json        # mixinstellingen en verwijzingen naar de audio
├── audio/              # WAV-bestanden van de sporen
└── backups/            # eerdere versies van project.json (laatste 10)
```

- `project.json` bevat `format` (`daw388-project`), `version` (formaatversie, nu 3), `app_version`, `master_db` (STEREO MASTER), `meter_post` (kanaalmeters na de fader, standaard `false`), `transport` (zie hierboven), `metronome`, `export_dir` (de gekozen exportmap, absoluut pad; ontbreekt: naast het project), `editor` (de sporen: `open` voor de SPOREN-weergave, `height` sinds 0.19.0 ongebruikt, `zoom` in pixels per seconde of leeg voor het hele nummer, `snap` voor RASTER; ontbreekt: dicht, 320, hele nummer, RASTER aan), `tape` (`mode` clean/388, ontbreekt: clean; `speed` 3.75/7.5/15, `kind` 456/250/911, `saturation`, `wow_flutter`, `noise`, `crosstalk` van 0 tot 2, `dbx` twee booleans, ontbreekt: aan), `mixer` (`mode` simple/388, ontbreekt: 388; `odd_db`, `even_db`, `mon` pgm/cue, `mono`, `aux_master_db`, `eff_master_db`, `phones_db`, `listen` stereo/aux/eff, `meter` lr/aux_eff, `links` (vier booleans voor de paren 1-2 tot 7-8; ontbreekt: niets gekoppeld), `effects` met `plate` (`decay_s`, `predelay_ms`, `tone`), `echo` (`time_ms`, `sync` off/quarter/eighth/dotted_eighth, `feedback`, `tone`) en `rtn` (twee keer `gain_db` en `pan`; ontbreken ze, dan zijn de RTN's dicht) en `to_pgm` (0 tot 3 voor TO PGM 1-2 tot 7-8; ontbreekt: uit)), `deck` (`machine` direct/quarter15/cassette en `keep_clean`; ontbreekt: direct, geen kopie), `mixes` (de mixen van het deck, de nieuwste eerst: `name`, `file` relatief zoals `mixes/Mix 3.wav`, `clean` als er een schone kopie is, `machine` en `seconds`; ontbreekt: geen) en per spoor `number`, `name`, `regions` (elk `file` met een relatief pad, `start` op de band en `offset` in het bestand in seconden, `length` en `name`), `fader_db`, `pan`, `mute` en `input` (de kanaalinstellingen), `channel` (`source` mic/line/rmx, `trim_db`, `aux_db`, `aux_pre`, `eff_db` (ontbreken ze, dan zijn de sends dicht: `SEND_CLOSED_DB`, -60 dB), `eq` met `low`, `mid` en `high` (elk `freq_hz` en `gain_db`; ontbreekt `eq`, dan is hij vlak), `assign`, `lr`, `direct`, `auto`) en `monitor` (`gain_db`, `pan`, `mute`).
- `length` ontbreekt alleen bij de enige regio van een spoor die vanaf 0:00 een heel bestand speelt waarvan de lengte nog niet bekend is: een spoor dat nog geladen wordt of waarvan het bestand ontbreekt. Zo'n spoor neemt niets nieuws aan (geen REC FUNCTION, geen Laad) tot het bestand geladen is of het spoor gewist.
- Een project met formaatversie 2 (0.16.0 en ouder) opent met per spoor één regio over het hele bestand vanaf 0:00. Een regio die niet klopt (geen lengte, overlap, negatieve tijden) wordt bij het openen weggelaten met een melding.
- Een project met formaatversie 1 (0.7.0 en ouder) opent als eenvoudig project: fader, pan en mute blijven de kanaalfader, elk kanaal krijgt de eenvoudige instelling (LINE, AUTO, DIRECT, L-R) en houdt zijn ingang. Een project van 0.8.0 of 0.9.0 (zonder `mode`) opent in de 388-stand.
- Opslaan kopieert audio van buiten het project naar `audio/`, elk bestand één keer, ook als meerdere regio's het gebruiken. Het origineel blijft staan. Bij een naamconflict krijgt de kopie een achtervoegsel (`take-2.wav`).
- `project.json` wordt eerst naar een tijdelijk bestand geschreven en daarna hernoemd, zodat een crash nooit een half bestand achterlaat.
- Autosave volgt 30 seconden na een wijziging, alleen als het project al een map heeft.
- Backups: bij elke handmatige opslag en hooguit elke 5 minuten bij autosave.
- Een project uit een nieuwere formaatversie wordt geweigerd met een melding.
- Bij het verlaten van een project (Close, New, Open of Quit, na de opslaan-vraag) gaan de bestanden in `audio/` en `mixes/` die het opgeslagen `project.json` niet gebruikt naar de prullenbak (`session::unused_audio`, `Platform::trash` met de crate `trash`; op macOS via NSFileManager, zodat er geen toestemming voor de Finder nodig is). Verborgen bestanden blijven staan. Kan het project niet gelezen worden of laat `open` een regio weg, dan gaat er niets weg. Een oudere backup die zo'n take gebruikte, mist hem daarna.

## SoundCraft

[SoundCraft](https://github.com/storytold/soundcraft) (MIT OR Apache-2.0) is bekeken als referentie. Het is een groot project (ruim 110.000 regels) dat vastzit aan eigen forks van egui en winit en aan eigen hulpbibliotheken, dus er is geen code rechtstreeks overgenomen. Wel gevolgd:

- Het patroon UI-handle tegenover audio-callback met commandokanaal en atomics.
- Apparaat zoeken op naam met terugval op het standaardapparaat (`app-desktop/src/main.rs`, met bronvermelding).
- Een scratchbuffer per callback zodat de callback niet alloceert, met omzetting naar het sampleformaat van het apparaat.

## Transport

Naar de handleiding van de 388 (Memory/Transport Controls):

- De bandpositie loopt in samples op de samplerate van de engine, met een fractie, zodat de pitch-knop de snelheid kan variëren (plus of min 15%, VARI/FIX). Tussen samples wordt met Hermite-interpolatie gelezen. De teller volgt de bandpositie, zoals de 388 de bandlengte meet.
- RESET zet het nulpunt op de huidige plek; de teller toont de tijd vanaf het nulpunt, met een minteken daarvoor.
- CUE onthoudt de huidige plek. STC zoekt het CUE-punt op (zonder CUE-punt: het begin). RTZ zoekt het nulpunt op. PLAY tijdens een zoekactie speelt bij aankomst.
- REW en F FWD spoelen op 30 keer de normale snelheid, stil, tot STOP, het begin of het einde van het langste spoor.
- REPEAT loopt van het nulpunt tot het CUE-punt. In de 388-modus spoelt de band terug en speelt opnieuw, en zet elke transporttoets behalve PLAY en RTZ REPEAT uit. In de cycle-modus springt de positie direct terug (ook bij RTZ en STC) en blijft REPEAT aan.
- Nulpunt, CUE-punt, REPEAT-modus, pitch, VARI/FIX, INSERT, AUTO PUNCH en de pre-roll worden in `project.json` bewaard onder `transport` (`pre_roll_seconds`; ontbreekt: 0).

## Opnemen

Naar de handleiding van de 388 (REC FUNCTION, REC, INSERT, Punch-in):

- REC FUNCTION maakt een spoor klaar (lampje knippert); tijdens de opname brandt het. REC start de opname op de klaargezette sporen, vanuit stop samen met PLAY. Zonder klaargezette sporen gaat de machine record-ready (REC knippert) en start REC FUNCTION de opname op dat spoor; nogmaals drukken punch-out.
- Punch-out met PLAY (speelt door), STOP, REW, F FWD, RTZ of STC, of automatisch bij het CUE-punt (de band stopt, of spoelt terug met REPEAT).
- INSERT: klaargezette sporen spelen de band tot de punch-in en schakelen dan naar de ingang. Wat je hoort volgt de MONITOR-sectie (zie Mixer). Meeluisteren via DAW 388 kan uit (direct monitoring van de interface); een spoor dat opneemt speelt dan niets.
- AUTO PUNCH: na REC wordt alleen tussen nulpunt en CUE-punt opgenomen, bij elke doorgang met REPEAT opnieuw. Met een pre-roll (Settings, AUTO PUNCH: uit, 1, 2 of 4 seconden, per project) begint REC vanuit stop zoveel seconden voor het nulpunt, net als elke doorgang met REPEAT; staat de band al eerder, dan begint hij daar (`Command::SetPreRoll`).
- De ingang draait op de samplerate van de uitvoer. De input-callback vult een lock-free ring, de output-callback leest per uitvoerframe een invoerframe, zodat band en ingang op dezelfde klok lopen. Bij twee apparaten met een eigen klok stuurt de engine bij door af en toe een frame over te slaan.
- Latencycompensatie: de tijd van opname tot callback (ingang) plus van callback tot weergave (uitgang), gemeten met de tijdstempels van cpal, plus de vulling van de ring, plus een handmatige correctie in milliseconden. Een opname wordt zoveel eerder op de band gelegd.
- De engine stuurt per spoor een stroom `Start(positie)`, samples en `Stop` naar een schrijver op een eigen thread, die elke take als 32-bit float WAV in een tijdelijke map zet. Daarna schrijft een achtergrondtaak de take als 24-bit WAV `NN_Naam_opnameN.wav` in `audio/` (alleen het opgenomen stuk), en wordt hij een regio op zijn plek die vervangt wat eronder lag, zoals op band. Takes van hetzelfde spoor worden op volgorde verwerkt. Een take die door latencycorrectie voor 0:00 zou beginnen, verliest dat stuk. Een take die binnenkomt nadat er een ander project is geopend, wordt niet geplaatst (het bestand blijft staan).
- Cmd+Z (Bewerken, Ongedaan maken) zet tot 50 stappen terug: opnames, laden, Laad en Wis. Cmd+Shift+Z doet ze opnieuw. Tijdens een opname kan dat niet. De bestanden blijven in `audio/` staan.
- Opnemen kan ook met de pitch-knop op VARI, zoals op band: de engine geeft de bandsnelheid mee met de take (`RecItem::Start`), en bij het opslaan rekent `recording::to_tape_time` de take met de hoge-kwaliteits-resampler om naar bandtijd. Wat op +10% is ingespeeld, beslaat 10% meer band en klinkt bij normale weergave langzamer en lager. Het bestand blijft op de samplerate van het project. Tijdens het opnemen staat de snelheid vast: de pitch-knop en VARI/FIX zijn uitgeschakeld, en de latencycompensatie wordt met de snelheid omgerekend.
- Een project zonder map vraagt bij REC eerst om op te slaan.
- Ingangsapparaat, meeluisteren en latencycorrectie zijn app-voorkeuren; de ingang per kanaal, INSERT en AUTO PUNCH worden per project bewaard. Staat een kanaal op een ingang die de interface niet heeft, dan gaat het naar een die er wel is, verdeeld als kanaal 1, 2, 3 op ingang 1, 2, 1 enzovoort. Dat gebeurt bij een nieuw project, bij het openen van een project en bij een ander apparaat; bij openen en wisselen zegt de statusregel welke kanalen verschoven.

## Export

- Knop EXPORT bij de transportsectie of Bestand, Exporteren. Het venster Export kiest: stereo bounce (met of zonder tape-karakter), losse sporen (per spoor aan of uit) met een verwerking, het bereik, het formaat en de map.
- Offline: `crates/ui/src/export.rs` maakt een tweede engine zonder apparaat op de exportsamplerate, op een achtergrondthread, en geeft hem dezelfde sporen en instellingen. De sporen worden daar uit hun regio's uitgerekend, met de bronnen via `rubato` op de exportsamplerate, zodat de export klinkt zoals de app. Eerst 3 s voorloop terwijl de band stilstaat (faders, sends en de echo-tijd zetten zich), dan het bereik, dan stopt de band en klinken galm en echo uit tot 0,5 s onder -90 dBFS (hooguit 10 s).
- Losse sporen: *met mixer en tape* is de mix met dat spoor op SOLO (stereo, met zijn eigen galm en echo; de som van alle stems is de bounce); *alleen tape* is het spoor via een neutraal kanaal door het tape-model (mono); *droog* is het spoor zelf, zijn regio's met hun fades (mono).
- Bereik: het hele nummer (van het begin tot het einde van het langste spoor) of van het nulpunt tot het CUE-punt; dan begint elk bestand op 0:00, of met stilte ervoor zodat het op de band past.
- WAV of AIFF (32 bit float als AIFF-C `fl32`), 16 bit met TPDF-dither, 24 bit of 32 bit float, 44,1, 48 of 96 kHz (standaard de rate van de audio in het project: die van de meeste bronnen, anders die van het apparaat); samplerate-conversie met `rubato`. Bestanden in de exportmap als `Naam_mix` en `Naam_01_Spoornaam`, waarbij Naam het veld Name in het Export-venster is (leeg: de projectnaam; het veld begint bij elk project leeg); een bestaand bestand krijgt `-2`. De exportmap is `Naam export` naast het pakket `Naam.daw388` (in het pakket zou de Finder de bestanden verbergen), bij een projectmap van vóór 0.24.0 `export/` erin. Choose folder... kiest een andere map, die met het project wordt bewaard; bestaat die map niet meer, dan gaat de export weer naast het project. Show in Finder (Windows: Show in Explorer) opent de map van de laatste export. Er wordt via een tijdelijk bestand geschreven; bij annuleren of een fout worden de bestanden van die export verwijderd.
- Een kanaal op MIC of LINE zonder AUTO is bij export stil (geen ingang).

## Tape

- Het tape-model werkt alleen op de weergave van de band, voor RMX, AUTO en de MONITOR-sectie. Opnames van een ingang blijven schoon, zodat het karakter altijd aan te passen of uit te zetten is. Een pingpong van band naar band neemt de weergave op, en dus het karakter, zoals op een echte machine.
- Venster Tape (knop TAPE bij de transportsectie, of Bestand, Tape-instellingen): Clean of 388, snelheid 3¾, 7½ of 15 IPS, tapesoort 456, 250 of 911, en SATURATIE, WOW & FLUTTER, RUIS en CROSSTALK van 0 tot 200% (100% is de machine).
- Per spoor: crosstalk van de buren (-75 dB), saturatie (pre-emphasis, zachte asymmetrische tanh met een aansturing per soort: 456 1,0, 250 1,6, 911 1,2, en de-emphasis), head bump (+1,5 dB op 40, 60 of 100 Hz), soortkleur op 8 kHz (250 -1 dB, 911 +1 dB), afrol in het hoog (10, 15 of 20 kHz), en ruis (-58 dBFS RMS bij 100% zonder dbx, alleen op sporen met audio terwijl de band speelt).
- dbx per groep (sporen 1-4 en 5-8, standaard aan): coderen voor de band (pre-emphasis, RMS-detector van 10 ms, 2:1 rond -20 dBFS, hooguit 40 dB versterking) en decoderen erna (1:2, de-emphasis). Het signaal komt er vrijwel ongeschonden uit; de ruis wordt mee uitgezet, dus ver weg in stiltes en hoorbaar onder muziek: het ademen. Saturatie en kleur zitten in het gecodeerde deel, wat een lichte mistracking geeft zoals echt.
- Wow en flutter verschuiven de afspeelpositie van de hele band (0,5 en 6 Hz, samen ongeveer 0,05% WRMS bij 7½ IPS; 3¾ twee keer zoveel, 15 IPS 0,6 keer).
- Op Clean gaat de band bit voor bit door. Een nieuw project staat op 388, 7½ IPS, 456; een project van 0.12.0 of ouder opent op Clean.

## Metronoom

- De klik wordt in de engine gemaakt (een korte sinus met snelle uitsterving, hoger op tel 1) en gaat alleen naar de uitvoer: niet in de mixmeters en nooit in een opname.
- Maat 1 begint aan het begin van de band, zodat RESET het ritme niet verschuift. Het tempo telt kwartnoten per minuut, ook in x/8; een tel is dan een achtste.
- De klik klinkt tijdens opnemen en aftellen, en tijdens gewoon afspelen alleen als dat is aangezet.
- Aftellen (1 of 2 maten) gebeurt bij REC vanuit stop. De band wacht; het maatraster loopt voor de band uit, zodat de klik na het aftellen zonder sprong doorloopt en de opname begint waar de band stond.
- Tempo, maatsoort, CLICK, volume, aftellen en "ook bij afspelen" worden per project bewaard onder `metronome`.

## Mixer

Twee standen, per project, met de schakelaar Eenvoudig | 388 in de bovenbalk:

- **Eenvoudig** (standaard voor een nieuw project): per spoor één strook met ingang (MIC of LINE), TRIM, EQ, PAN, REC, MUTE en fader. Elk kanaal staat op AUTO met DIRECT en L-R; de PGM-bussen, de MONITOR-sectie en MON zijn verborgen.
- **388**: de volledige routering hieronder. Van Eenvoudig naar 388 verandert niets aan het geluid. Van 388 naar Eenvoudig vraagt de app eerst als de 388-routering daarbij verdwijnt; fader, PAN, MUTE, EQ, TRIM en ingang blijven, RMX wordt LINE.
- **Compacte console** (View, Compact console): laat EQ en AUX in de strips weg, de effecten (EFFECT RTN, PLATE, ECHO), de AUX- en EFF-MASTER en de meterknoppen L-R en AUX-EFF. Ze blijven werken, je ziet ze alleen niet. Zo past de console op een laag scherm (1920 bij 1080) op een leesbare grootte. App-voorkeur `compact_console`; ontbreekt die, dan kiest de app bij het starten compact als de volle console kleiner dan 85% (`COMPACT_BELOW`) zou worden.
- **SOLO** per spoor (een DAW-gewoonte, de 388 heeft hem niet): zolang er een spoor gesoloed is, hoor je alleen de gesoloode sporen, via hun L-R-kanaal en hun MONITOR-rij. Bussen en opnames merken er niets van. SOLO wordt niet in het project bewaard en vloeit kort over, zodat er geen tik is.
- **LINK** per paar (1-2, 3-4, 5-6, 7-8; een afwijking van de 388, zoals SOLO): een toets in elke strip en twee ringetjes tussen de spoorkoppen in SPOREN. Gekoppeld zijn fader, MUTE, SOLO, REC FUNCTION, het kanaal (bron, TRIM, EQ, AUX, EFF, ASSIGN, L-R, DIRECT, AUTO) en de MONITOR gelijk; PAN en de MONITOR-pan spiegelen; de ingang loopt door (IN n en IN n+1, zonder IN n+1 geen ingang). De naam blijft los. `link.rs`: `link_from` maakt van de ene kant de andere; `sync_links` vergelijkt na elk frame elk gekoppeld paar met het vorige frame en zet de kant die veranderde op de andere, zodat geen knop van LINK hoeft te weten. SOLO en REC zitten niet in die momentopname; `link_touched` zegt welke kant werd ingedrukt. Aanzetten: het rechterspoor neemt het linker over, een PAN in het midden wordt helemaal links (in de 388-stand ook in de MONITOR). Uitzetten verandert niets. Niet in undo, zoals alle mixerstanden.
- **AUTO** (een afwijking van de 388, zoals DIRECT): het kanaal speelt de band, en de ingang zodra zijn spoor de ingang hoort (op REC, met INSERT pas vanaf het inprikpunt). De ingang gaat door TRIM en de voorversterker, dan naar DIRECT, dan door de EQ; de band gaat alleen door de EQ. De opname krijgt dus geen EQ, en bij het afspelen zit hij er één keer op. Een AUTO-kanaal zonder ingang speelt de band en neemt stilte op.

Naar het blokschema en Features and Controls in de handleiding van de 388:

- Kanaal: bron (MIC, LINE of RMX), TRIM, fader, PAN, ASSIGN 1-2/3-4/5-6/7-8 en L-R. RMX is de weergave van het spoor met hetzelfde nummer; zolang dat spoor zijn ingang hoort (REC FUNCTION aan en opnemend of zonder INSERT) is RMX stil, zodat er geen lus ontstaat.
- PAN verdeelt over de oneven (links) en even (rechts) bus van een ASSIGN-paar. De PGM MASTERS ODD en EVEN regelen bussen 1, 3, 5, 7 en 2, 4, 6, 8.
- Spoor N neemt PGM-bus N op, of met DIRECT kanaal N na TRIM en EQ, voor de fader. DIRECT is een afwijking van de 388: een snelle opnameroute naast de bussen. Opnemen vraagt geen ingang: van band naar band bouncen kan ook zonder ingangsapparaat.
- MONITOR: per spoor GAIN, PAN en mute. Met MON op PGM hoort de monitor de bus (of het DIRECT-signaal); op CUE volgt hij de tabel uit de handleiding: de ingang zolang het spoor zijn ingang hoort, anders de band als die speelt, anders niets.
- De STEREO MASTER krijgt de L-R-kanalen, of de MONITOR-mix als geen kanaal op L-R staat. Daarna MONO. Daarna het mixdown deck (`tape::MixdownDeck`, alleen met MIX REC aan): LISTEN STEREO hoort dan het deck. Zolang de band speelt (of een REPEAT-zoekslag met spelen daarna) gaan de frames van het deck en eventueel de schone mix als `MixItem` door een eigen ring naar de schrijver. Stopt de band, dan loopt de mix door tot de schone mix een halve seconde onder -80 dBFS is (hooguit 15 s), zodat de staart van galm en echo erop staat; een transporttoets breekt die staart af. De metronoom komt pas daarna. Een mix die speelt (`Command::PlayMix`) vervangt de console op de uitgang, zonder master en MONO; de band stopt dan.
- Meeluisteren via de interface: live bronnen worden wel opgenomen maar nergens gehoord; de engine houdt per bus een opname- en een luistersom bij.
- Zonder L-R hoor je de sporen via de MONITOR-sectie (de opnamestand van de 388). Een nieuw project begint in de eenvoudige stand; daar staat elk kanaal op L-R. REC op een spoor waarvan het kanaal niet op L-R staat terwijl andere dat wel doen, geeft een melding: je hoort het dan nergens.
- Latencycompensatie geldt alleen als de opname een live bron bevat (bepaald bij de punch-in). Een bounce van band naar band ligt sample-precies onder de bron.
- MIC gaat na TRIM door een nagebootste voorversterker: tot -6 dBFS schoon, daarboven een zachte tanh-knie naar een plafond onder 0 dBFS, licht asymmetrisch (even harmonischen). LINE en RMX zijn schoon.
- EQ: drie RBJ-piekfilters met Q 0,9, elk ±15 dB. LOW 50 Hz tot 1 kHz (standaard 100 Hz), MID 500 Hz tot 5 kHz (1 kHz), HIGH 2,5 tot 15 kHz (8 kHz). De engine krijgt frequentie en gain, vloeit ze per sample over en rekent elke 32 samples de coëfficiënten opnieuw uit op zijn eigen samplerate. Een band die vlak staat wordt overgeslagen, dus een vlakke EQ laat het signaal bit voor bit door.
- In de strook is elke band één concentrische knop: slepen in het midden is gain, op de ring frequentie (logaritmisch). Dubbelklik zet het aangeklikte deel terug.
- OL: de PRE-piek van het kanaal (na de EQ) boven -3 dBFS, 0,5 s nagloeiend. De UI leidt hem af uit de PRE-meterwaarde; er is geen apart signaal voor.
- Sends, in beide standen: AUX met PRE (na TRIM en voorversterker, voor EQ, fader en MUTE) of POST (na fader en MUTE, voor PAN), en EFF na fader en MUTE. Ze vloeien over zoals de fader. Een live bron gaat bij meeluisteren via de interface ook niet naar AUX of EFF. SOLO raakt de sends niet, zodat een koptelefoonmix blijft staan.
- AUX MASTER en EFF MASTER gaan elk naar een eigen interface-uitgang (vanaf 3; app-voorkeuren `aux_output` en `eff_output`). Een uitgang die het apparaat niet heeft wordt overgeslagen. AUX en EFF op dezelfde uitgang worden opgeteld.
- Hoofduitgang: STEREO, AUX of EFF (mono op beide kanten), dan MONITOR/PHONES, dan de klik met zijn eigen volume. De stereometers meten voor PHONES; met METER op AUX-EFF tonen ze AUX en EFF na hun master.
- Effecten (ingebouwd): een plate reverb op AUX en een tape echo op EFF, zoals op de 388. Ze krijgen de AUX- en EFF-som na de masters, maar alleen van sporen die je hoort (SOLO); de interface-uitgangen houden alles. De returns gaan via EFFECT RTN 1 (plate, stereo, PAN als balans) en RTN 2 (echo, mono) naar de stereobus voor de STEREO MASTER, ook als de MONITOR-mix de stereobus vult. Met TO PGM (keuzelijst bij EFFECT RTN, alleen in de 388-stand) gaan ze in plaats daarvan naar de bussen van een paar (links oneven, rechts even) en komen ze dus op de band, zoals een effect in de PGM BUSS IN van de 388; de effecten krijgen dan de sends van alle sporen, los van SOLO. Een export zet de returns altijd op de stereobus; SIMPLE zet TO PGM uit.
- Plate: topologie naar Dattorro (pre-delay, diffusie, een tank van twee helften), DECAY 0,5 tot 6 s, PRE-DELAY 0 tot 100 ms, TONE.
- Echo: maximaal 2 s, TIME 40 tot 800 ms of SYNC 1/4, 1/8, 1/8 gepunteerd op het metronoomtempo, FEEDBACK tot 0,9, TONE. TIME glijdt naar een nieuwe waarde zoals een bandmotor; de lus wordt donkerder, verzadigt zacht en heeft een lichte wow.
- Wie AUX als koptelefoonmix gebruikt, draait RTN 1 dicht. Een fysiek effect kan ook: AUX of EFF naar een interface-uitgang, terug via een kanaal op LINE.

### Routing in de praktijk

In de eenvoudige stand is het: ingang kiezen, REC, spelen. Zolang een spoor op REC staat hoor je de ingang, anders de band. De fader en PAN zijn wat je hoort. Voor pingpong en de bussen schakel je naar 388; hieronder gaat het over die stand.

![Signaalroute 0.8.0](design/daw388_routering_0_8_0.png)

Er zijn twee routes: wat er op band komt (kanaal, bus, spoor) en wat je hoort (MONITOR, STEREO MASTER). Alle acht sporen zijn mono, net als op de 388. Stereo ontstaat bij het luisteren en mixen door PAN; een stereobron neem je op als twee sporen.

- **Opnemen op één spoor (bijvoorbeeld gitaar op 3):** kanaal 3 op LINE of MIC, ingang kiezen, DIRECT aan. Spoor 3 wapenen en opnemen. Hoe hard je het hoort regel je in MONITOR rij 3.
- **Stereobron opnemen (bijvoorbeeld op 5 en 6):** kanaal 5 op de linker ingang en kanaal 6 op de rechter, allebei DIRECT. In MONITOR spoor 5 links en 6 rechts zetten.
- **Pingpong naar mono (sporen 1 tot 3 naar 4):** kanalen 1 tot 3 op RMX, ASSIGN 34 aan, PAN helemaal rechts (bus 4). De faders maken de balans. Spoor 4 wapenen en opnemen.
- **Pingpong naar stereo (sporen 3 tot 5 naar 7 en 8):** kanalen 3 tot 5 op RMX, ASSIGN 78 aan; PAN is nu de stereoplek tussen bus 7 (links) en 8 (rechts). Beide sporen wapenen, want met alleen 8 neem je alleen de rechterkant op. In MONITOR 7 links en 8 rechts zetten, en M aan bij 3 tot 5 als je ze niet dubbel wilt horen.
- **Bounce Setup** (`crates/ui/src/bounce.rs`, Edit, Bounce Setup... of de toets BOUNCE onder LISTEN, in de compacte console naast SIMPLE/388): doet de twee pingpong-recepten hierboven in één keer. Apply (`bounce_setup`) zet de console op 388; de bronnen op RMX, alleen de ASSIGN-toets van het doel, L-R, DIRECT en REC uit, bij een mono doel PAN naar de kant van de bus (oneven links, even rechts), bij een paar blijft PAN staan; met het vinkje de bronnen in de MONITOR op mute; met Include reverb and echo TO PGM op het paar van het doel (bij één doelspoor beide RTN-PAN's naar zijn kant). Het doel: ASSIGN, L-R en DIRECT uit, REC aan, MONITOR aan (een paar links en rechts, mono in het midden), bij een paar met het vinkje LINK aan. Een mono doel op een gekoppeld paar ontkoppelt dat paar. Alle kanalen gaan van L-R af: zolang er één op L-R staat, komt de MONITOR niet op STEREO. Verder blijven andere sporen en de PGM MASTERS staan; het venster waarschuwt bij audio op het doel, een dichte PGM MASTER en dichte returns (`bounce_notes`). Het venster heeft de delen "Mix these tracks" (alleen sporen met audio, gekoppelde bronnen samen, `choose_sources`), "Onto" (een stereopaar of één spoor) en "Options", met onderaan in één regel wat Apply klaarzet (`bounce_summary`). De app neemt niet zelf op en de knopstanden zitten niet in undo.
- **Mixdown:** alle kanalen op RMX met L-R aan. Kanaalfaders en PAN zijn dan de mix; de MONITOR-mix is niet meer te horen zolang er een kanaal op L-R staat.
- **CUE of PGM:** op CUE hoort een gewapend spoor zijn ingang (met INSERT de band tot het inprikpunt) en een niet gewapend spoor de band. Op PGM hoort elk spoor altijd zijn bus.

## MIDI

- MIDI learn (`crates/ui/src/midi.rs`): de kanaalfaders, PAN, MUTE en SOLO per spoor, de STEREO MASTER, PITCH (alleen in VARI en niet tijdens een opname, met 64 als normale snelheid) en PLAY, STOP, REC en RTZ zijn te koppelen (`MidiControl`). Rechtsklik, MIDI Learn: het eerste CC-bericht of de eerste ingedrukte noot wordt de koppeling (`MidiBinding`: poort, kanaal, CC of noot, nummer). Eén bron stuurt één element: opnieuw leren verhuist hem. Klok, pitch bend en SysEx tellen niet mee. Esc breekt het leren af. Een gekoppeld element heeft een groen stipje en in het menu Forget MIDI; Settings, MIDI toont de ingangen en de koppelingen. De koppelingen staan in `settings.json` (`Preferences.midi`), niet in het project.
- Waarden: een fader en de STEREO MASTER via hun stand op de fader (`fader_position`), zodat 0 dB op dezelfde plek ligt; PAN met 64 als midden. Pickup per koppeling: niets tot de controller binnen 2 stappen van de stand op het scherm komt of hem passeert. Een toets: een noot boven 0 of een CC boven 63 is indrukken; MUTE en SOLO wisselen. Een CC van 0 binnen 0,35 s na het indrukken is loslaten, en die toets geldt daarna als gewone toets; komt de 0 later, dan is het een toets die zichzelf omzet (BCF2000) en betekent hij uit.
- Terugmelding (`midi_feedback`, elk frame na `sync_links`): elk gekoppeld element dat veranderde gaat als CC (of noot) naar de uitgang met dezelfde naam, zodat motorfaders en lampjes meedoen; MUTE en SOLO als 127 of 0. Wat van de controller zelf kwam, gaat niet terug. Een verandering op het scherm laat de pickup weer wachten. Na het openen van een project of New gaat alles opnieuw.
- Het platform levert de berichten (`Platform::midi_poll`, `midi_inputs`, `midi_send`). De desktop-app doet dat met `midir` (`crates/app-desktop/src/midi.rs`): elke ingang wordt verbonden, berichten gaan via een kanaal en wekken de UI, en hooguit elke 2 seconden zoekt hij nieuwe of verdwenen poorten. De engine merkt niets: de app zet de waarden zoals de muis dat doet, dus LINK werkt vanzelf.

## Bewerken

- De hele UI schaalt mee met het venster in stappen van 5% (`skin::zoom`, 50% tot 125%), gemeten aan wat de console, de kop en de sporen het vorige frame nodig hadden. Omdat tekst per zoom net anders afrondt, houdt `next_zoom` de huidige stap vast zolang hij binnen 1% past en gaat hij pas omhoog met 1% ruimte over; anders kon de zoom rond een stap elk frame heen en weer springen (trillend beeld, opgelost in 0.32.1).
- De menu's krijgen hun tekst via `mac_text` (lib.rs): 13 punt gedeeld door de zoom, zodat ze op het scherm altijd de maat van macOS hebben. De vensters op papier (`skin::paper`) gebruiken 13 punt en 12 voor toelichtingen, maar schalen nog mee met de zoom. De labels op de console blijven klein: die staan op het vaste raster.
- De spoornamen staan op een strook schilderstape (`skin::tape`): elke strip tekent zijn stuk en onthoudt waar (`tape_rows`), daarna vult `paint_tape_gaps` de stukken over de scheidingslijnen op, zodat het één strook is. De tekst is Permanent Marker (`fonts::marker_font`). De scheidingslijnen tussen de secties zijn zo hoog als de inhoud van het vorige beeld (`console_height`), en de console staat gecentreerd op wat hij het vorige beeld nodig had. De zoom gaat in stappen van 2%; na een wijziging wacht `zoom_wait` twee beelden, want sommige delen nemen hun maat van het vorige beeld en anders slingerde de zoom.
- Knoppenrijen onderaan een venster op papier krijgen een vaste hoogte (`allocate_ui_with_layout` met 34 punt): een `with_layout(right_to_left)` neemt in egui alle beschikbare hoogte en maakte het venster zo hoog als het scherm.
- De voorkeur `tooltips` (standaard aan) zet `interaction.tooltip_delay` van egui op oneindig als hij uit staat (`apply_tooltips`).
- MP3: `ExportFormat::Mp3` in `project::export`, geschreven met `mp3lame-encoder` (LAME, LGPL, gebouwd met cc uit de broncode van de crate) op 320 kbps en de beste kwaliteit, met een ID3-titel uit de bestandsnaam. Boven 48 kHz wordt eerst met `resample_hq` omgezet. Het exportvenster biedt MP3 alleen zonder losse sporen.
- Updates op de Mac (`app-desktop/src/install.rs`): `Platform::installer` geeft een installer als de app uit een bundel draait in een map waarin hij mag schrijven. Die downloadt `DAW-388-<versie>-macos.dmg` van de release, koppelt hem met `hdiutil`, kopieert de app met `ditto` naast de huidige, controleert met `codesign` (geldig en Team ID HS386KSWR7), `spctl` ("Notarized Developer ID") en `plutil` (de versie), zet de huidige opzij, de nieuwe op zijn plek en de oude in de prullenbak. Na Restart start `main` de nieuwe app met `open -n` zodra eframe klaar is (`relaunch_on_exit`). Getest door een als 0.38.0 gebouwde app naar de echte v0.38.1 te laten updaten.
- Log en crashrapporten (`app-desktop/src/logging.rs`, `app-desktop/src/crash.rs`, `ui/src/crash.rs`): een eigen `log::Log` om het filter van `env_logger` schrijft naar stderr, naar `<config>/DAW 388/logs/daw388.log` (bij de start en boven 1 MB naar `daw388.old.log`; lukt dat niet, bijvoorbeeld bij een tweede instantie, dan geen bestand) en naar een buffer met de laatste 200 regels. De thuismap wordt `~` (`anonymize`, ook Windows-vormen). De panic-hook (`crash::install`, gezet in `main` voor `run_native`) logt niets zelf, leest de buffer met `try_lock`, schrijft `crash-<tijd>.txt` met `Backtrace::force_capture` en houdt er 10. `Platform::pending_crash` geeft het nieuwste rapport; is de naam anders dan `preferences.crash_seen`, dan vraagt `crash_dialog` het één keer (wacht op andere vragen). De mailto-URL codeert alles behalve `A-Za-z0-9-._~` en blijft onder 1800 tekens. In debugbuilds panickt `DAW388_TEST_PANIC=main` of `=thread` om het te proberen. Spec: `docs/superpowers/specs/2026-11-26-crashlog-design.md`
- Faders en knoppen zijn getekend naar de 388 (`fader`, `knob`, `knob_scale` en `eq_knob` in `crates/ui/src/lib.rs`): de fader met streepjes aan beide kanten en een gearceerd vak bij 0 dB, de knoppen met een schaal van elf streepjes van -135 tot +135 graden (langer in het midden als het bereik rond 0 ligt, zoals pan, EQ en pitch). De niveauknoppen lopen lineair in dB van -60 tot +6; 0 dB staat dus ver rechts. De teller (`led_counter`) krijgt zijn breedte mee: 262 in de MIXER-kolom, net als het tapevenster, 232 in TRACKS.
- Twee weergaven: MIXER (de hele console, meeschalend met het venster) en SPOREN (de sporen over het hele venster, met daarboven de VU-brug, de teller en de transporttoetsen). De leren armsteun onderaan of Tab wisselt; de weergave wordt per project bewaard.
- Per spoor in SPOREN een kleine fader voor het volume en een PAN-knop, dezelfde waarden als in de mixer.
- Werkbalk: SPLITS (S), KNIP (Cmd+X), KOPIEER (Cmd+C), PLAK (Cmd+V), WIS (Delete), RASTER, zoom (−, PAST, +), rechts de stand van undo en het tempo. De sneltoetsen werken alleen in SPOREN en geen tekstveld de focus heeft.
- Tijdlijnbalk: klikken zet de band daar, slepen selecteert een tijdvak over alle sporen. Met RASTER aan toont hij maten (maat 1 begint aan het begin van de band, zoals de klik), anders minuten en seconden; het nulpunt en het CUE-punt staan erin.
- Regio's: klikken selecteert (Shift voegt toe of haalt weg), klikken op een leeg stuk haalt de selectie weg. Slepen verschuift de selectie, ook naar een ander spoor; met Alt sleep je een kopie; een rand slepen kort in of trekt terug tot het einde van de opname. Wat op een plek komt, vervangt wat er lag. Een spoor zonder naam krijgt de naam van het spoor waar de audio vandaan komt, anders die van de regio. Raakt een spoor door een bewerking leeg, dan verliest het zijn naam (zoals met CLEAR); de mixer toont een naam van een leeg spoor gedimd, zonder naam een streepje.
- SPLITS splitst de geselecteerde regio's op de afspeelpositie, zonder selectie alle sporen. KNIP, KOPIEER en WIS werken op het tijdvak als er een is, anders op de geselecteerde regio's. Knippen van een tijdvak is een splice (de rest schuift aan); een geplakt tijdvak wordt op de afspeelpositie ingevoegd. Geplakte regio's komen op de afspeelpositie, elk op zijn eigen spoor.
- Vastklikken op tellen (met RASTER), randen van regio's, nulpunt, CUE-punt en afspeelpositie, binnen 8 pixels; Cmd ingedrukt is vrij.
- Zoomen met Cmd en scrollen rond de muis, of met Cmd+Links en Cmd+Rechts, scrollen schuift door de tijd. Tijdens het afspelen bladeren de sporen mee.
- Bestanden uit de Finder komen op het spoor onder de muis (en de sporen erna), op de tijd onder de muis (vastgeklikt zoals in de liniaal, Cmd is vrij), samen één undo-stap. Op de spoornamen: vanaf de afspeelpositie. Tijdens het slepen omlijnt de app de sporen waar de bestanden komen, met een streep op de tijd. winit geeft bij het slepen geen muispositie door; op macOS vraagt `Platform::pointer_in_window` hem aan het venster (`mouseLocationOutsideOfEventStream`). Waar dat niet kan (Windows), komen ze op het laatst aangeklikte spoor vanaf de afspeelpositie.
- Op een gekoppeld paar (LINK): een regio kiezen kiest ook zijn tegenhanger op het andere spoor (zelfde begin en lengte), dus verschuiven, knippen, splitsen en wissen werken op beide. Inkorten trekt dezelfde rand van de tegenhanger mee; CLEAR wist beide sporen in één stap. Verschuiven naar andere sporen kan alleen per heel paar naar een gekoppeld paar (`linked_delta`), anders blijft de selectie op haar sporen.
- Dubbelklik op de naam van een spoor wijzigt hem. Naast de naam staan M, S en R: MUTE, SOLO en REC FUNCTION, dezelfde waarden als op de strip.
- Een spoor dat nog geladen wordt of waarvan het bestand ontbreekt, neemt niets nieuws aan; bewerkingen over alle sporen wachten tot het geladen of gewist is. Tijdens een opname kan er niet bewerkt worden.
- Undo-namen: Splitsen, Knippen, Splice, Plakken, Invoegen, Wissen, Verwijderen, Verschuiven, Kopiëren, Inkorten, Naam, Importeren, Laden, Wis en Opname spoor N.

## Laden

Een bron (audiobestand) wordt op een achtergrondthread gedecodeerd en naar de samplerate van het apparaat omgezet (via `Platform::spawn`), één keer, hoeveel regio's hem ook gebruiken. Daarna wordt elk spoor dat hem gebruikt opnieuw uitgerekend. Bronnen en sporen hebben elk een volgnummer; een te laat resultaat wordt genegeerd. Bij een apparaatwissel worden de bronnen opnieuw omgezet en de sporen opnieuw uitgerekend.

- Laad in de strook zet een bestand als regio op het spoor, vanaf de afspeelpositie op het moment van kiezen; het vervangt alleen dat stuk.
- Een stereobestand (Laad of slepen) wordt bij het laden ook in twee mono-bestanden `naam L.wav` en `naam R.wav` (24 bit) in de tijdelijke map geschreven. Links komt op het spoor, rechts op het volgende, PAN helemaal links en rechts, samen één undo-stap; bij bewaren gaan ze naar `audio/`. Is het volgende spoor bezet (of er komt al iets op) of bestaat het niet, dan komt het mono op één spoor met een melding. Op een oneven spoor koppelt een stereobestand het paar (LINK), tenzij de app-voorkeur `link_stereo_imports` (Settings, Import) uit staat.
- Laad op een gekoppeld paar laadt vanaf het linkerspoor: een stereobestand over beide sporen (ook als het rechterspoor iets bevat), een monobestand op allebei, samen één undo-stap.
- "8 audiobestanden laden..." en bestanden op de opdrachtregel vervangen de sporen 1 tot 8 (op naamvolgorde) door één regio vanaf 0:00, samen één undo-stap.

## Audio-uitvoer

- De gekozen uitvoer (apparaat, samplerate, buffergrootte, en de uitgangen voor AUX en EFF) is een app-voorkeur, geen projectinstelling. Ze staat in `settings.json` in de configuratiemap van het systeem (macOS: `~/Library/Application Support/DAW 388/`, Windows: `%APPDATA%\DAW 388\`).
- Openen gaat in deze volgorde: het gekozen apparaat, anders het standaardapparaat (met de melding "... is not connected: playing through ..."), anders de stille klok. De stille klok laat de engine in echte tijd draaien zonder geluid, zodat transport, teller en meters blijven werken.
- Meldt cpal dat het apparaat weg is (`DeviceNotAvailable` of `StreamInvalidated`), dan opent de app meteen opnieuw volgens die volgorde, op dezelfde bandpositie. Zolang de uitvoer niet het gekozen apparaat is, kijkt de app elke 2 seconden of het terug is en schakelt dan terug.
- Een samplerate die het apparaat niet biedt, of een buffergrootte buiten zijn bereik, valt terug op de standaard van het apparaat.

## Bekende beperkingen

- Import van WAV, AIFF, FLAC en MP3. MP3 begint en eindigt met een beetje stilte (encodervertraging); andere formaten (OGG, AAC) nog niet.
- Samplerate-conversie bij het afspelen gebruikt Hermite-interpolatie; de export gebruikt `rubato`.
- Het tape-karakter zit alleen in de weergave; bij de export kies je of het meegaat. Pingpong kan alleen in de 388-stand; Bounce Setup zet die stand zelf aan.
- Een bus die een live ingang en de band tegelijk opneemt, wordt gecompenseerd voor de ingang; het banddeel komt dan de apparaatlatency te vroeg op het nieuwe spoor.
- Op macOS vraagt het systeem bij het eerste gebruik van een ingang om toegang tot de microfoon. Zolang de app als los programma vanuit de terminal draait, hoort die toestemming bij de terminal.
- De macOS-app is ondertekend met een Developer ID (hardened runtime, alleen de microfoon in `packaging/macos/entitlements.plist`) en de DMG wordt genotariseerd en gestapled in GitHub Actions; de secrets en de uitleg staan in `packaging/macos/SIGNING.md`. Zonder secrets valt `bundle.sh` terug op ad hoc. Versies tot en met 0.38.0 zijn niet ondertekend. De Windows-app is niet ondertekend (SmartScreen).
- Windows: 10 en 11, 64-bit. Windows 7 en 8 kan niet (Rust ondersteunt ze niet meer). Op Windows op ARM draait de x64-versie via emulatie, niet getest. Audio loopt via WASAPI; ASIO wordt nog niet ondersteund, dus de vertraging bij opnemen kan hoger zijn dan in een DAW met ASIO.
- Op macOS is het standaard app-menu uitgezet, zodat Cmd+Q via de opslaan-vraag loopt. Afmelden, herstarten en Stop in het Dock-menu vragen het ook: `app_delegate.rs` beantwoordt `applicationShouldTerminate:` met "later", de UI stelt de vraag en geeft het antwoord terug. Op Windows stopt de app bij afmelden of afsluiten nog zonder vraag (zie de roadmap); autosave beperkt het verlies dan tot de laatste 30 seconden.

## Versiebeheer

- GitHub: openbare repo `tonvanderkolk/daw-388` (openbaar sinds 31-10-2026), met een Engelse beschrijving. `.github/FUNDING.yml` wijst naar Buy Me a Coffee (`tvdk71`); in de app opent Help, Support DAW 388... die pagina (`Platform::open_url`).
- `design/ref/` (handleiding en foto's van de 388) en de oude mockups in `design/` staan in `.gitignore` en horen niet in de repo; alleen het routeringsschema `design/daw388_routering_0_8_0.png` staat erin.
- Commits gaan met het noreply-adres van GitHub, niet met een persoonlijk e-mailadres.
- Controleren op updates (`crates/ui/src/update.rs`): bij het starten, als `check_updates` aan staat en de vorige controle (`update_checked_at`) een dag oud is, haalt een achtergrondthread `api.github.com/repos/tonvanderkolk/daw-388/releases/latest` op via `Platform::fetcher` (in de desktop-app `ureq`, 10 seconden time-out) en vergelijkt `tag_name` met de eigen versie (als getallen). De laatst gevonden versie wordt bewaard (`latest_version`), zodat de melding ook zonder nieuwe controle blijft. Een nieuwere versie geeft een melding en Help, Download DAW 388 ...; Help, Check for Updates... doet het met de hand. Fouten blijven stil, behalve bij de handmatige controle.
- Wachtwoorden en tokens horen in `CREDENTIALS.md` (staat in `.gitignore`).
