# MIDI learn voor de hele console

Datum: 26-11-2026. Bouwt voort op `2026-11-05-midi-learn-design.md` (versie 0.37.0). Twee keer nagekeken door een aparte review tegen de code; de verbeteringen zijn verwerkt.

## Doel

Elke knop en elke toets met twee standen op de console moet met MIDI learn aan een controller te koppelen zijn, niet alleen de faders, PAN, MUTE, SOLO, de STEREO MASTER, PITCH en PLAY, STOP, REC en RTZ. Ton gebruikt controllers met gewone knoppen (een keyboard van Evolution) en met eindeloze knoppen (een Behringer BCF2000). Beide soorten moeten werken.

Het leren met de rechtsklik, Forget MIDI, de lijst in Settings en de opslag in `settings.json` (voor alle projecten) blijven voor de gebruiker zoals ze zijn. Onder de motorkap veranderen het leren, pickup en de terugmelding wel (zie hieronder).

## Nieuwe doelen

Per spoor (1 tot en met 8):

| Doel | Veld | Bereik en schaal |
|---|---|---|
| TRIM | `channel.trim_db` | `trim_range(channel.source)`, lineair; het bereik wordt bij elk bericht opnieuw gelezen |
| EQ HIGH, MID, LOW gain | `channel.eq.<band>.gain_db` | -15 tot +15 dB, lineair (nieuwe constante `EQ_GAIN_DB`, nu een letterlijke waarde in `eq_knob`) |
| EQ HIGH, MID, LOW freq | `channel.eq.<band>.freq_hz` | `EQ_RANGES[band]` (LOW 0, MID 1, HIGH 2), logaritmisch met `freq_fraction` en `fraction_freq` |
| AUX, EFF | `channel.aux_db`, `channel.eff_db` | `MIN_DB..=MAX_DB`, lineair zoals de knop (`MIN_DB` is -60, getoond als -inf) |
| MONITOR gain | `monitor.gain_db` | `MIN_DB..=MONITOR_MAX_DB`, lineair |
| MONITOR pan | `monitor.pan` | -1 tot 1, gecentreerd zoals PAN |
| Toetsen | `channel.aux_pre` (PRE), `armed` (REC), `monitor.mute`, `channel.assign[0..4]` en `channel.lr` (ASSIGN), `channel.direct` (DIRECT), `channel.auto` (AUTO) | aan of uit |
| R in TRACKS | `armed` | aan of uit (nu alleen M en S, `drawer.rs:276`) |

De EQ-knop is dubbel: het midden is de versterking en de ring de frequentie. Elke band krijgt twee doelen. Het rechtsklikmenu van de knop heeft **MIDI Learn Gain** en **MIDI Learn Frequency**, met elk een eigen Forget.

Algemeen:

| Doel | Veld | Schaal |
|---|---|---|
| PGM MASTERS ODD en EVEN | `mixer.odd_db`, `mixer.even_db` | de fadercurve |
| AUX MASTER, EFF MASTER, MONITOR/PHONES | `mixer.aux_master_db`, `mixer.eff_master_db`, `mixer.phones_db` | lineair zoals de knop |
| EFFECT RTN 1 en 2 | `mixer.effects.rtn[i].gain_db` en `.pan` | lineair, pan gecentreerd |
| PLATE | `mixer.effects.plate.decay_s`, `predelay_ms`, `tone` | zoals de knop (de bereiken zijn nu letterlijke waarden in `console.rs` en worden eerst constanten) |
| ECHO | `mixer.effects.echo.time_ms`, `feedback`, `tone` | zoals de knop (idem) |
| Toetsen | MON (PGM of CUE), MONO, METER PRE/POST (`meter_post`, alleen in de eenvoudige routing), LINK 1-2 tot en met 7-8, PUNCH (`auto_punch`), MIX REC en CLEAN in het mixdown deck | aan of uit |
| VARI | `vari` (de toetsen VARI en FIX samen als één doel), roept ook `send_pitch` aan; uitgegrijsd tijdens opnemen | aan of uit |
| Transporttoetsen | REW, F FWD, INSERT, REPEAT, CLICK, RESET, CUE, STC, TAP | wat de toets met de muis doet |

Bij het bouwen worden alle bereiken en schalen uit de knoppen zelf overgenomen (dezelfde constanten), niet opnieuw bedacht.

Niet in deze versie: keuzes met meer dan twee standen (MIC, LINE, RMX, LISTEN, METER, de SYNC van de echo), LOAD en CLEAR, de toetsen die een venster openen (TAPE, EXPORT, BOUNCE) en de knoppen in vensters (Bounce Setup, Export, Settings) en undo voor de mixer (zie Undo).

## Toetsen werken zoals met de muis

Een toets via MIDI doet precies wat een klik doet, met dezelfde weigeringen (een spoor dat niet klaargezet kan worden) en dezelfde neveneffecten (AUTO zet RMX om naar LINE, `console.rs:333`). Bestaande functies: `toggle_arm` (lib.rs), `set_link` (link.rs), `set_auto_punch` (lib.rs) en `set_mix_rec` (deck.rs). PRE, ASSIGN, DIRECT, AUTO, MONO, MON, MONITOR MUTE en CLEAN worden nu in de UI-code zelf omgezet. Die gaan eerst naar eigen functies (`toggle_pre(t)`, `toggle_assign(t, n)` enzovoort), die zowel de muis als MIDI aanroepen. Zo kan het gedrag niet uit elkaar groeien.

## Verborgen en uitgegrijsde knoppen

- Alles wat de compacte console weglaat (EQ, AUX, EFF, EFFECT RTN, PLATE, ECHO, AUX MASTER, EFF MASTER, de meter-toetsen) werkt onzichtbaar door (`console.rs:234`) en blijft via MIDI werken.
- Wat bij de andere routing hoort (in de eenvoudige routing: ASSIGN, DIRECT, AUTO, de MONITOR-sectie met MON en ODD en EVEN; in de 388-routing: METER PRE/POST) doet via MIDI niets zolang die routing niet aan staat.
- Een knop die uitgegrijsd is (bijvoorbeeld ECHO TIME als SYNC aan staat, of PITCH buiten VARI) doet via MIDI niets.
- Leren kan alleen op een knop die in beeld is, zoals nu.

## Opslag zonder risico voor oudere versies

`Preferences::load` geeft de standaardinstellingen terug bij elke fout in `settings.json`. Een koppeling die een versie niet kent, zou dus alle instellingen wissen (audioapparaat, recente projecten). Versie 0.39.0 is al uit en leest hetzelfde bestand. Daarom:

- Het veld `midi` blijft precies zoals het is en bevat alleen de doelen van 0.37.0 (in het oude formaat, `{"kind": "fader", "track": 2}`). Oudere versies lezen het dus zonder fout.
- De nieuwe doelen gaan in een nieuw veld `midi_console`. Oudere versies negeren het (er is geen `deny_unknown_fields`), maar wissen het bij de eerstvolgende keer dat ze de instellingen opslaan. Wie terug gaat naar 0.39.0, houdt dus de oude koppelingen en verliest de nieuwe. Dat staat in de CHANGELOG. Bij opslaan komen oude doelen in `midi` en nieuwe in `midi_console`; bij het laden worden ze samengevoegd.
- Het nieuwe veld gebruikt interne tagging met benoemde velden: `{"kind": "eq_gain", "track": 2, "band": "high"}`, `{"kind": "rtn_gain", "rtn": 0}`, `{"kind": "link", "pair": 0}`. Alle indexen (`track`, `rtn`, `pair`) tellen vanaf 0, zoals `track` nu; op het scherm vanaf 1, `{"kind": "mono"}`.
- Beide velden worden per element gelezen (`deserialize_with` over een lijst `serde_json::Value`): een element dat niet te lezen is, wordt overgeslagen en gelogd, de rest blijft. Zo kan ook een latere versie de lijst uitbreiden.
- `MidiBinding` krijgt `mode` met `#[serde(default)]` (absolute). Een oude versie negeert het veld. Een koppeling in `midi` die relatief is, verliest in een oude versie alleen die soort.

In de code wordt `MidiControl` één enum met interne tagging en benoemde velden (`Fader { track }`, `EqGain { track, band }`, ...). `Fader { track }` geeft dezelfde tekst als het oude `Fader(2)` (`{"kind":"fader","track":2}`), dus één enum schrijft beide velden. `Preferences` houdt twee lijsten (`midi` en `midi_console`); hulpfuncties voegen ze samen bij het laden en splitsen ze bij het opslaan, op grond van of een doel al in 0.37.0 bestond. Alle `match`-regels op `Control::Fader(t)` gaan mee om.

## Waar de code komt

- `crates/ui/src/midi_targets.rs` (nieuw): per doorlopend doel de naam, het bereik, de schaal en het lezen en schrijven van de waarde, plus het bijsturen van de engine (`send_channel`, de mixer-instellingen, de effecten) en `mark_dirty`. `to_cc` en `from_cc` werken met die beschrijving voor alle doelen.
- `crates/ui/src/midi.rs`: leren, pickup, toetsen, relatieve knoppen en terugmelding.
- `console.rs`, `drawer.rs`, `deck.rs` en `lib.rs`: `midi_target` bij elke nieuwe knop en toets, en de nieuwe `toggle_*`-functies. De knoppen staan binnen leningen van `self.tracks` en `effects`; daarom worden paren (response, doel) verzameld en wordt `midi_target` daarna aangeroepen, zoals `drawer.rs:275` al doet. Voor de EQ-knop krijgt `midi_target` een variant met meer dan één doel op één response (Learn en Forget per doel).

## Eindeloze knoppen

Een eindeloze knop in relatieve stand stuurt een stap in plaats van een stand. Twee vormen worden ondersteund:

- **Relative** (twee-complement): 1 tot en met 63 is zoveel stappen omhoog, 65 tot en met 127 is 128 min de waarde stappen omlaag; 0 en 64 doen niets.
- **Relative (64)**: 65 tot en met 127 is de waarde min 64 stappen omhoog, 0 tot en met 63 is 64 min de waarde stappen omlaag; 64 doet niets.

Eén stap is één stap op de CC-schaal: de nieuwe waarde is `from_cc((to_cc(huidig).round() as i32 + n).clamp(0, 127) as u8)`. Afronden (niet afkappen) is nodig: `to_cc` geeft een kommagetal en 63,9999 afgekapt plus 1 zou op dezelfde stand blijven. Bij pan precies in het midden wordt van 64 uit gestapt. Zo voelt een stap op een fader of een frequentieknop net zo als één tik van een gewone knop. Bij relatieve knoppen is er geen pickup: `apply_midi` kiest eerst op de soort en slaat pickup over.

**Terugmelding:** `midi_feedback` slaat relatieve koppelingen over (de soort staat op de koppeling, niet op het doel). Wie de lichtringen van de BCF2000 wil laten meelopen, zet de knop op de controller in de vaste stand.

**Terugmelding van toetsen:** alle toetsen met twee standen sturen 127 (aan) of 0 (uit) terug, zoals MUTE en SOLO nu. REC per spoor stuurt de stand klaargezet, niet het knipperen. MON stuurt 127 bij PGM, VARI 127 bij VARI. De transporttoetsen sturen niets terug, zoals nu.

## Leren en de soort raden

Leren bindt nu bij het eerste bericht. Voor een doorlopend doel en een CC-bericht wordt dat:

1. Het eerste CC-bericht legt de bron vast en start een wachttijd van 0,4 seconde. De status zegt "Keep turning...".
2. Alle berichten van die bron in die tijd worden opgevangen en niet uitgevoerd; berichten van andere bronnen doen niets. Esc breekt af.
3. Daarna wordt de soort geraden, de koppeling gemaakt en opgeslagen. Tijdens het wachten vraagt de app zelf een nieuw beeld aan (`request_repaint_after`), zodat het wachten ook afloopt als er geen MIDI meer komt.

Voor een toets, of een note op een doorlopend doel, blijft het bij het eerste bericht.

De regels voor het raden, met alle opgevangen waarden (minstens twee nodig, anders vast):

De regels worden van boven naar beneden gelezen; de eerste die past, beslist.

1. Alle waarden zijn 1 tot en met 15 of 113 tot en met 127, en minstens één keer staat dezelfde waarde direct na elkaar (zoals 1, 1 of 127, 127): Relative.
2. Alle waarden zijn 49 tot en met 79 en minstens één keer staat dezelfde waarde direct na elkaar: Relative (64).
3. Anders: vast.

Een herhaling gaat voor, omdat een gewone knop alleen bij een verandering iets stuurt en dus nooit twee keer dezelfde waarde achter elkaar. Zo wordt ook een versnellende encoder (1, 1, 5, 5, 9 of 65, 67, 70, 70) goed herkend.

Een eindeloze knop stuurt bij draaien steeds dezelfde stap (1, 1, 1 of 65, 65, 65); een gewone knop stuurt steeds een andere waarde. Dat is het verschil waarop het raden rust. Het blijft een gok: een gewone knop die stil staat en trilt (2, 3, 2) of heel langzaam draait, kan verkeerd uitvallen. Daarvoor is de keuze met de hand.

**Met de hand:** het rechtsklikmenu van een gekoppeld doorlopend doel krijgt **Knob Type** met **Absolute**, **Relative** en **Relative (64)**. De lijst in Settings toont de soort achter een relatieve koppeling, bijvoorbeeld "EQ HIGH GAIN 3 ← BCF2000, ch 1, CC 82, relative". De namen van de EQ-doelen zijn "EQ HIGH GAIN 3" en "EQ HIGH FREQ 3". De uitleg in Settings wordt: "Right-click (Ctrl-click) any knob or key on the console and choose MIDI Learn."

## LINK

`sync_links` kopieert elke frame het hele kanaal en de MONITOR-instellingen naar het andere spoor van een gekoppeld paar (`link.rs`). EQ, TRIM, AUX, EFF, PRE, ASSIGN en MONITOR lopen dus vanzelf mee, ook via MIDI. Het andere spoor krijgt zijn terugmelding bij de volgende `midi_feedback`.

## Undo

De mixer kent geen undo, met de muis niet en via MIDI niet (`history.rs` bewaart alleen de inhoud van de sporen en de mixen). MIDI volgt de muis: geen undo. Undo voor de mixer is een eigen onderwerp en valt buiten deze versie.

## Tests

- Elk nieuw doorlopend doel: CC 0 en 127 geven het begin en het eind van het bereik, CC 64 de middenstand bij pan; EQ freq is logaritmisch; TRIM volgt het bereik van MIC, LINE en RMX.
- `to_cc` en `from_cc` zijn elkaars omgekeerde binnen één stap voor elk doel.
- Relative: 1 en 127 zijn een stap omhoog en omlaag, 3 is drie stappen; Relative (64): 65 en 63, 64 doet niets; aan de randen blijft de waarde binnen het bereik; geen pickup.
- Raden: 1, 1, 2, 1 en 127, 127, 126 en 1, 1, 5, 5, 9 zijn Relative; 65, 65, 66 en 63, 63 en 65, 67, 70, 70 zijn Relative (64); 0, 3, 7, 12 en 60, 62, 64 zijn vast; één bericht is vast.
- Een stap omhoog en omlaag verzet elk doel echt (ook na de logaritmische schaal en bij pan in het midden).
- Leren met wachttijd: tijdens het wachten verandert de knop niet, Esc breekt af, een andere bron doet niets.
- Knob Type met de hand verandert de soort en wordt opgeslagen.
- Terugmelding: relatieve koppelingen krijgen niets, vaste wel; toetsen sturen 127 en 0.
- Toetsen: REC klaarzetten weigert hetzelfde als met de muis; VARI doet niets tijdens opnemen; AUTO zet RMX om naar LINE; ASSIGN doet niets in de eenvoudige routing; AUX werkt in de compacte console.
- LINK: een EQ-knop op spoor 1 beweegt spoor 2 mee na `sync_links`.
- `settings.json`: een bestand van 0.39.0 laadt ongewijzigd; oude doelen blijven in `midi`, nieuwe gaan naar `midi_console` en terug; een onbekende `kind` wordt overgeslagen en `output_device` en `recent` blijven; het nieuwe bestand is te lezen met de structuur van 0.39.0 (test met een kopie van de oude typen).

## Documentatie

- Handleiding, hoofdstuk "MIDI controllers": alle knoppen en toetsen, de dubbele EQ-knop, eindeloze knoppen en Knob Type.
- CHANGELOG, ROADMAP, PROJECT.md, CLAUDE.md en de versie in Cargo.toml (0.40.0, of 0.41.0 als het crashrapport eerst apart uitkomt).
