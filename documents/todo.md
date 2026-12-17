# TODO — Hi Happy Garden

## Relays (`main/src/drivers/relays.rs`)

Cosa manca rispetto alla logica di errore delle zone di `hardware_shield.md` §7 / §7.1.
La sequenza di accensione (passi 0–4) e lo spegnimento sono già implementati.

| # | Priorità | Funzionalità | Stato attuale | Cosa serve | Rif. |
|---|---|---|---|---|---|
| 1 | ~~Alta~~ Fatto | Stato dei guasti persistente e bloccante | Fatto: `ZoneState` per zona (`Ok` / `Blocking(Short\|NoClose)` / `Warning(OpenCircuit)`) e latch `CriticalFault` (`RestCurrent`, `ZoneWelded`, `MasterShort`, `Overcurrent`), controllati prima di K5. Un `OcFault` dell'ISR fuori sequenza diventa `Short` delle zone chiuse, critico se nessuna lo era. Reset con `reset_zone()` / `reset_faults()`, letture con `zone_state()` / `critical_fault()` | Vedi "Punto 1: cosa resta" sotto | §7 Regole |
| 2 | Alta | Esito dettagliato al chiamante | `set_relay_state` restituisce solo `OsalRsBool`. `Sprinkler::step` tratta ogni rifiuto come "salta la zona" | `Result<RelayStatus, RelayFault>` o un enum di esito: 24 V assenti → sospendi e riprova; non chiude o corto → salta la zona; incollato → ferma tutto; circuito aperto → `Ok` con avviso. Cambia il trait `traits/relays.rs` | §7 tabella |
| 3 | Alta | Controllo durante l'irrigazione (passo 5) | Nessun controllo periodico. Se scatta l'ISR del corto, K5 si apre ma `Sprinkler` non lo sa: il flag `Disbursement*` resta alzato e il bit della zona resta in `CLOSED`, quindi ogni partenza successiva viene rifiutata | `poll()` / `monitor()` chiamata dal task di `Sprinkler`: `OcFault`, `RelayFbN` = 0, RMS nella finestra, `SupplySense` (feedback che cade senza 24 V **non** è un guasto del relè) | §7.1 accensione passo 5, eventi asincroni |
| 4 | Alta | Serializzazione delle sequenze | Race (TOCTOU) tra `check_all_zones_are_off()` e le scritture: due chiamanti (Sprinkler, comando AT, test) possono sovrapporre le sequenze | Mutex attorno all'intera sequenza `set_state_true` / `set_state_false` | – |
| 5 | Media | K5 incollato allo spegnimento (passo 2b) | Dopo `RelayMaster = 0` non si misura la corrente | Misura RMS dopo l'apertura di K5: corrente ancora presente → K5 incollato, errore critico | §7.1 spegnimento 2b |
| 6 | Media | Cambio di zona con K5 acceso (passo 2a) | K5 si apre sempre all'ultima `false` e `set_relay_state(true)` richiede anche K5 aperto: ogni cambio di zona cicla K5 e ripete lo spunto di MV | Decidere: API `switch_zone(from, to)` o `begin_cycle` / `end_cycle`, oppure allineare il §7.1 al comportamento attuale | §7.1 spegnimento 2a |
| 7 | Media | Controllo periodico a riposo | Non implementato | `idle_check()` a intervalli: con tutto spento, RMS sopra soglia → relè incollato | §7.1 eventi asincroni [proposta] |
| 8 | Media | K5 incollato all'avvio | Non implementato | In `init`, con K5 = 0: accendere una zona per circa 100 ms e verificare che `RelayFbN` resti a 1 | §7.1 eventi asincroni [opzionale] |
| 9 | Media | MV scollegata o K5 che non chiude | "master-noclose" si presenta come "relè di zona non chiude" (la zona finisce in guasto per errore); "mv-open" non ha regola | Al passo 2 usare la base misurata con solo K5: sotto `MIN_CURRENT_COUNTS` → MV aperta o K5 non chiude | §7.1 accensione passo 2 |
| 10 | Bassa | Telemetria leggibile | L'avviso di circuito aperto finisce solo nel log | Getter per ultimo RMS per zona, base di MV, offset, tensione del bus e stato dei guasti, per display, LED RGB, comando AT ed entità diagnostiche HA | §8 Interfacce |
| 11 | Bassa | Soglie configurabili | Soglie definite come `const` | Spostarle nella config persistente, con valori di default da tarare sul banco | §7 |
| 12 | Bassa | `turn_off_all_relays` più veloce | Circa 400 ms anche con tutto spento (un `FEEDBACK_SETTLE` per zona) | Saltare le zone non chiuse in `CLOSED` e aprire K5 esplicitamente in fondo | – |
| 13 | Bassa | Campionamento indipendente dal tick | `measure_current` presume un tick da 1 ms | Calcolare i campioni dal tick reale o usare un timer | §5.3 |
| 14 | Bassa | Documentazione | "Stato del firmware (2026-12-02)" del §7.1 superato (Sprinkler che scrive sul GPIO, K5 non gestito) | Aggiornare la sezione | §7.1 |

### Punto 1: cosa resta

| # | Cosa | Dettaglio | Rif. |
|---|---|---|---|
| 1a | Reset da pannello | Voce di menu che chiama `Relays::reset_zone()` / `reset_faults()`, con conferma | §7 Regole |
| 1b | Reset e lettura da comando AT | Comando per leggere `zone_state()` / `critical_fault()` e per azzerarli; aggiornare `at_commands.md` | §8 Interfacce |
| 1c | Reset e stato da Home Assistant | Entità diagnostiche per lo stato di ogni zona e per l'errore critico, pulsante di reset | `home_assistant_integration.md` |
| 1d | Segnalazione del guasto | Oggi il guasto finisce solo nel log: LED RGB e display devono mostrare zona bloccata / errore critico (vedi punto 10) | §8 Interfacce |
| 1e | Persistenza al riavvio | Lo stato è in RAM: un riavvio azzera anche l'errore critico. Decidere se salvarlo in flash (almeno il critico e i bloccanti) | §7 Regole |
| 1f | Reset con un relè ancora incollato | `reset_faults()` non controlla nulla: con un'uscita ancora chiusa in `CLOSED` o un feedback attivo andrebbe rifiutato o almeno segnalato | – |
| 1g | Attribuzione di `OC_TRIPPED` senza mutex | `settle_trip()` assegna lo scatto alle zone chiuse in `CLOSED`: con due chiamanti in parallelo può colpire la zona sbagliata o consumare lo scatto di una sequenza in corso. Si risolve con il punto 4 | punto 4 |
| 1h | `Sprinkler` con errore critico | `start_head` prova e scarta tutte le zone in coda una per una: con il critico attivo va sospesa l'irrigazione senza svuotare la coda. Si risolve con il punto 2 | punto 2 |
| 1i | Scelte da confermare | Corto di MV (K5 da solo) trattato come critico `MasterShort`; "relè non chiude" trattato come bloccante (il §7 dice solo "zona in guasto"). Riportarle nel §7 | §7 tabella |
| 1j | K5 che non chiude attribuito alla zona | "master-noclose" mette la zona in `Blocking(NoClose)` invece di un guasto di K5 (punto 9) | punto 9 |
| 1k | Test mancanti | Scatto dell'ISR durante l'irrigazione attribuito alla zona chiusa (`settle_trip`, legato a T3); scatto senza zone chiuse → critico `Overcurrent`; `reset_zone` su una periferica che non è una zona | – |
| 1l | Verifica build | ~~`RawMutexGuard::acquire` che restituisce `Result`~~ corretto (`apps/wifi.rs`, `drivers/filesystem.rs`, `drivers/rtc.rs`, `drivers/wifi.rs`, `drivers/gpio.rs`). `cargo check` per `thumbv8m.main-none-eabi` passa; il firmware completo non è stato compilato né provato sulla scheda (manca `arm-none-eabi-gcc` sulla macchina di sviluppo) | – |

### Test da aggiungere (`main/src/drivers/relays/tests.rs`, scenari emulatore)

| # | Scenario | Atteso |
|---|---|---|
| T1 | ~~Colonna "stato dei guasti" nella tabella `CASES`~~ Fatto | Guasto bloccante / avviso / nessuno per ogni caso |
| T2 | ~~Reset manuale dopo un guasto bloccante~~ Fatto (`test_zone_reset`) | La zona riparte |
| T3 | Corto durante l'irrigazione (ISR) | `poll()` segnala il corto, zona e K5 aperti |
| T4 | 24 V che mancano durante l'irrigazione | Nessun guasto del relè, partenze sospese |
| T5 | K5 incollato rilevato al passo 2b dello spegnimento | Errore critico |
| T6 | ~~Seconda partenza dopo un errore critico~~ Fatto (`test_critical_latch`) | Rifiutata **senza** chiudere K5 |
