# Integrazione Home Assistant — Hi Happy Garden

Stato al 2026-11-28. Documento di analisi: nessuna modifica al codice è stata fatta.

## 1. Sommario

Hi Happy Garden si collega a Home Assistant (HA) via **MQTT con MQTT Discovery**: il firmware
pubblica le proprie entità (4 valvole, durata manuale, stop, sensori di stato e diagnostica) e HA
le crea da solo, senza YAML.

Il firmware ha già parte dell'infrastruttura (sorgente `Mqtt` nel parser, flag `MqttCmd`, lwIP con
ALTCP/TLS, mbedTLS linkato). Mancano il client MQTT, la sua configurazione, un'API per l'avvio
manuale delle zone e il task che fa da ponte verso HA.

- **Server consigliato:** Home Assistant OS con l'add-on Mosquitto.
- **App Android/iOS ufficiali:** compatibili senza nulla di specifico nel firmware, perché parlano
  solo con il server HA.
- **RAM stimata:** circa 15–20 KB senza TLS, circa 50–65 KB di picco con TLS, su 520 KB di SRAM
  di cui circa 305 KB di heap libc oggi non assegnati staticamente (vedi §7).
- **Effort stimato:** circa 9–15 giorni/persona, test su HW compresi (vedi §9).

## 2. Stato attuale del firmware

MQTT è previsto nell'architettura ma non è collegato: i comandi in arrivo da MQTT oggi verrebbero
scartati con `Channel is not set`.

| Elemento | Dove | Stato |
|---|---|---|
| `Source::Mqtt`, `StatusFlag::MqttCmd` | `main/src/traits/rx_tx.rs`, `main/src/apps/signals/status.rs` | Presente |
| Slot `MQTT_CHANNEL` nel parser AT | `main/src/apps/parser.rs:67` | Presente, mai impostato (nota del bug #9 in `open_bugs.md`) |
| Regola di sessione UART/MQTT | `at_commands.md:43` | Presente: una sessione aperta da una sorgente blocca l'altra |
| `LWIP_ALTCP`, `LWIP_ALTCP_TLS_MBEDTLS` | `inc/hhg-config/pico/lwipopts.h` | Attivi |
| `MQTT_OUTPUT_RINGBUF_SIZE` | default lwIP (`mqtt_opts.h`) | 256 byte: troppo piccolo per la discovery |
| `MEM_SIZE` (heap interno lwIP) | `lwipopts.h` | 4000 byte: stretto per client MQTT + pbuf TX |
| Libreria `pico_lwip_mqtt` | `CMakeLists.txt:399` | Commentata |
| `pico_mbedtls` | `CMakeLists.txt:398` | Linkata (già usata per AES/SHA-256) |
| `MBEDTLS_SSL_CLI_C`, `SSL_TLS_C`, `X509_CRT_PARSE_C` | `inc/hhg-config/pico/mbedtls_config.h` | Attivi; `SSL_IN_CONTENT_LEN` al default (16 KB) |
| Configurazione MQTT (broker, credenziali) | `main/src/apps/config.rs` | Assente |
| Avvio manuale di una zona per N minuti | `main/src/apps/sprinkler.rs`, `screen_route/manual.rs` | Assente: c'è solo lo stop (`DisbursementForcedStop`) |
| Client MQTT, driver pico ed emulatore | `main/src/drivers/` | Assente |

## 3. Architettura proposta

```mermaid
flowchart LR
    subgraph FW["Firmware (Pico 2 W)"]
        CFG["MqttConfig<br/>config.rs + AT+MQTT"]
        DRV["Driver MQTT<br/>drivers/pico/mqtt.rs<br/>drivers/emulator/mqtt.rs"]
        BR["Task bridge HA<br/>apps/home_assistant.rs"]
        PAR["Parser AT<br/>MQTT_CHANNEL"]
        SPR["Sprinkler<br/>+ API avvio manuale"]
        SIG["StatusSignal / ErrorSignal"]
    end
    BRK["Broker Mosquitto"]
    HA["Home Assistant"]
    APP["App Android / iOS"]

    CFG --> DRV
    DRV <-->|"TCP / TLS"| BRK
    BRK <--> HA
    HA <--> APP
    DRV -->|"zone/+/set, stop/set, manual_min/set"| BR
    DRV -->|"at/cmd"| PAR
    PAR -->|"at/resp"| DRV
    BR -->|"start / stop"| SPR
    SIG -->|"bit relè, errori"| BR
    BR -->|"discovery, stati, diag"| DRV
```

Componenti:

1. **Driver MQTT** (`drivers/pico/mqtt.rs` + trait in `traits/`), con lo stesso schema a funzioni di
   `NetworkFn` / `lwip.rs`. Le chiamate `mqtt_*` vanno fatte sotto
   `cyw43_arch_lwip_begin/end`. Va scritta anche la versione per l'emulatore
   (`drivers/emulator/mqtt.rs`, ad esempio verso un Mosquitto locale) per i test su host.
2. **`MqttConfig`** in `config.rs`, sul modello di `NtpConfig`: host, porta, client id (dal serial
   o da `pico_unique_id`), utente, password cifrata con l'AES di `drivers/encrypt.rs`, TLS on/off,
   abilitazione. Più il comando `AT+MQTT` (`?`, `=?`, `=<...>` con login).
3. **Task bridge HA**: pubblica la discovery e gli stati, riceve i comandi delle entità e li esegue
   direttamente su `sprinkler`, **senza passare dal parser AT**.
4. **Canale AT grezzo**: `at/cmd` → `Parser::on_receive(Source::Mqtt, ...)`, risposte su `at/resp`
   tramite il `SetTransmit` registrato in `MQTT_CHANNEL`. Resta soggetto a login. Serve per
   amministrazione e debug remoto, non per HA.

## 4. Schema dei topic MQTT

Tutti i topic del dispositivo stanno sotto `hhg/<sn>/`, dove `<sn>` è il serial (`AT+CNF=sn`, max 16
caratteri) ristretto a `[A-Za-z0-9_-]`. Il topic più lungo è di circa 40 caratteri, sotto il limite
di 128 di `MQTT_VAR_HEADER_BUFFER_LEN`.

| Topic | Direzione | Payload | Retained |
|---|---|---|---|
| `hhg/<sn>/avail` | dispositivo → broker | `online` / `offline` (anche LWT) | sì |
| `hhg/<sn>/zone/<0..3>/state` | dispositivo → HA | `open` / `closed` | sì |
| `hhg/<sn>/zone/<0..3>/set` | HA → dispositivo | `OPEN` / `CLOSE` | no |
| `hhg/<sn>/running` | dispositivo → HA | `ON` / `OFF` | sì |
| `hhg/<sn>/manual_min/state` | dispositivo → HA | minuti, es. `10` | sì |
| `hhg/<sn>/manual_min/set` | HA → dispositivo | minuti, es. `10` | no |
| `hhg/<sn>/stop/set` | HA → dispositivo | `PRESS` | no |
| `hhg/<sn>/next_run` | dispositivo → HA | ISO 8601 con offset, es. `2026-11-29T06:30:00+01:00` | sì |
| `hhg/<sn>/diag` | dispositivo → HA | `{"rssi":-61,"ip":"192.168.1.40","err":0,"hwerr":0}` | sì |
| `hhg/<sn>/at/cmd` | client → dispositivo | riga AT, es. `AT+ZN?` | no |
| `hhg/<sn>/at/resp` | dispositivo → client | risposta AT, es. `+ZN: ...` | no |
| `homeassistant/status` | HA → dispositivo | `online` / `offline` (birth di HA) | sì |

Sottoscrizioni del dispositivo: `hhg/<sn>/zone/+/set`, `hhg/<sn>/manual_min/set`,
`hhg/<sn>/stop/set`, `hhg/<sn>/at/cmd`, `homeassistant/status`. Non `hhg/<sn>/#`, che farebbe
ricevere al dispositivo i propri stati.

## 5. Payload di discovery

Un messaggio retained per entità su `homeassistant/<component>/hhg_<sn>/<object>/config`, con le
abbreviazioni di HA (`uniq_id`, `cmd_t`, `stat_t`, ...) per stare nel buffer di uscita. La discovery
per entità è preferita a quella per device (`homeassistant/device/.../config`), che metterebbe tutto
in un unico JSON da alcuni KB.

| Entità | Component | Object id | Note |
|---|---|---|---|
| Zona 1–4 | `valve` | `zone0` … `zone3` | `dev_cla: water`, nome = descrizione zona (`AT+ZN=<n>,ds`) |
| Durata manuale | `number` | `manual_min` | min 1, max da allineare al limite del firmware, `ent_cat: config` |
| Stop irrigazione | `button` | `stop` | `pl_prs: PRESS` |
| In irrigazione | `binary_sensor` | `running` | `dev_cla: running` |
| Errore | `binary_sensor` | `problem` | `dev_cla: problem`, da `diag` via template |
| WiFi RSSI | `sensor` | `rssi` | `dev_cla: signal_strength`, dBm, diagnostica |
| Indirizzo IP | `sensor` | `ip` | testo, diagnostica |
| Prossima irrigazione | `sensor` | `next_run` | `dev_cla: timestamp` |

Il blocco `dev` completo va **solo nella prima entità**; nelle altre basta
`"dev":{"ids":["hhg_<sn>"]}`, perché HA unisce le entità al device tramite l'identificativo.

**Valvola** — `homeassistant/valve/hhg_<sn>/zone0/config` (circa 450 byte con `dev` completo):

```json
{"name":"Prato","uniq_id":"hhg_<sn>_z0","dev_cla":"water",
 "cmd_t":"hhg/<sn>/zone/0/set","stat_t":"hhg/<sn>/zone/0/state",
 "avty_t":"hhg/<sn>/avail",
 "dev":{"ids":["hhg_<sn>"],"name":"Hi Happy Garden","mf":"Hi Happy Garden",
        "mdl":"Pico 2 W","sw":"<fw_ver>","sn":"<sn>"},
 "o":{"name":"hhg-fw","sw":"<fw_ver>"}}
```

Senza `pos_t` la valvola è aperta/chiusa, senza posizione; i default `OPEN`/`CLOSE` e
`open`/`closed` coincidono con lo schema dei topic. Con `stat_t` impostato HA non è "ottimistico":
mostra lo stato reale pubblicato dal firmware.

**Durata manuale** — `homeassistant/number/hhg_<sn>/manual_min/config`:

```json
{"name":"Durata manuale","uniq_id":"hhg_<sn>_mmin","cmd_t":"hhg/<sn>/manual_min/set",
 "stat_t":"hhg/<sn>/manual_min/state","min":1,"max":120,"step":1,
 "unit_of_meas":"min","mode":"box","ent_cat":"config",
 "avty_t":"hhg/<sn>/avail","dev":{"ids":["hhg_<sn>"]}}
```

**Stop** — `homeassistant/button/hhg_<sn>/stop/config`:

```json
{"name":"Stop irrigazione","uniq_id":"hhg_<sn>_stop","cmd_t":"hhg/<sn>/stop/set",
 "pl_prs":"PRESS","avty_t":"hhg/<sn>/avail","dev":{"ids":["hhg_<sn>"]}}
```

**In irrigazione** — `homeassistant/binary_sensor/hhg_<sn>/running/config`:

```json
{"name":"In irrigazione","uniq_id":"hhg_<sn>_run","dev_cla":"running",
 "stat_t":"hhg/<sn>/running","avty_t":"hhg/<sn>/avail","dev":{"ids":["hhg_<sn>"]}}
```

**Errore** — `homeassistant/binary_sensor/hhg_<sn>/problem/config`:

```json
{"name":"Errore","uniq_id":"hhg_<sn>_err","dev_cla":"problem","ent_cat":"diagnostic",
 "stat_t":"hhg/<sn>/diag",
 "val_tpl":"{{ 'ON' if value_json.err|int(0) or value_json.hwerr|int(0) else 'OFF' }}",
 "avty_t":"hhg/<sn>/avail","dev":{"ids":["hhg_<sn>"]}}
```

**WiFi RSSI** — `homeassistant/sensor/hhg_<sn>/rssi/config` (l'IP è uguale, con
`val_tpl` `{{ value_json.ip }}` e senza unità né `dev_cla`):

```json
{"name":"WiFi RSSI","uniq_id":"hhg_<sn>_rssi","dev_cla":"signal_strength",
 "unit_of_meas":"dBm","stat_cla":"measurement","ent_cat":"diagnostic",
 "stat_t":"hhg/<sn>/diag","val_tpl":"{{ value_json.rssi }}",
 "avty_t":"hhg/<sn>/avail","dev":{"ids":["hhg_<sn>"]}}
```

**Prossima irrigazione** — `homeassistant/sensor/hhg_<sn>/next_run/config`, con
`"dev_cla":"timestamp"` e `"stat_t":"hhg/<sn>/next_run"`. Il valore è calcolato da RTC, timezone e
DST; se l'ora non è sincronizzata (`NtpError`) non va pubblicato.

## 6. Flusso runtime nel firmware

Il dispositivo si annuncia una volta alla connessione, poi pubblica solo i cambi di stato, letti
dall'event group `StatusSignal` senza polling.

1. **Connessione al broker** quando sale `WifiReady`: LWT `hhg/<sn>/avail` = `offline` retained,
   keep-alive circa 60 s. Riconnessione con backoff se cade il WiFi o il broker.
2. **Connesso**: pubblica `avail` = `online` (retained), fa le sottoscrizioni, poi pubblica tutti i
   config di discovery e tutti gli stati, **uno alla volta**: su `ERR_MEM` da `mqtt_publish` attende
   e riprova.
3. **`homeassistant/status` = `online`** (riavvio di HA): ripubblica config e stati.
4. **Cambio relè**: il task bridge attende sui bit `DisbursementZoneRelay0..3` e pubblica
   `zone/<n>/state` e `running`.
5. **Diagnostica**: `diag` ogni circa 60 s e a ogni cambio di `ErrorSignal` /
   `HardwareErrorSignal`.
6. **Comandi da HA**, eseguiti direttamente sull'API di `sprinkler`:
    - `zone/<n>/set` = `OPEN` → avvia la zona n per `manual_min` minuti (API da creare);
    - `zone/<n>/set` = `CLOSE` o `stop/set` → imposta `DisbursementForcedStop`, che oggi chiude
      tutti i relè;
    - payload non validi → ignorati con un log;
    - lo stato si pubblica solo quando il relè è cambiato davvero.
7. **Canale AT grezzo**: `at/cmd` → parser, risposta su `at/resp`.
8. **Commit di `AT+ZN`** (descrizione zona cambiata): ripubblica il config di quella valvola, così
   il nome in HA si aggiorna.
9. **Factory reset (`AT+SYS=fr`)**: prima di cancellare il filesystem pubblica un payload vuoto
   retained su ogni `.../config`, così HA rimuove le entità.

## 7. Stima RAM

### 7.1 Situazione attuale (dal build `build/hi-happy-garden-rs.elf`)

RP2350: 520 KB di SRAM; il linker riserva gli ultimi 8 KB a `scratch_x/y` (stack dei core), quindi
la RAM principale va da `0x20000000` a `0x20080000` (512 KB).

| Area | Dimensione | Fonte |
|---|---|---|
| `.data` | 9 860 B (9,6 KB) | `arm-none-eabi-size -A` |
| `.bss` | 201 536 B (196,8 KB), di cui 144 KB heap FreeRTOS | `size -A`, `configTOTAL_HEAP_SIZE (144*1024)` |
| Fine statico (`__end__`) | `0x20033AE8` → 211 688 B (206,7 KB) | `.elf.map` |
| Heap libc (`__end__` → `__HeapLimit`) | 312 600 B (circa 305 KB) | `.elf.map` |
| Heap interno lwIP | 4 000 B (in `.bss`) | `MEM_SIZE` in `lwipopts.h` |

Allocatori in gioco:

- **Rust (osal-rs)** → `pvPortMalloc`, cioè l'heap FreeRTOS da 144 KB. Lo stesso heap ospita gli
  stack dei task.
- **mbedTLS** → `calloc` della libc (`__wrap_malloc` del pico-sdk), cioè l'heap libc da circa
  305 KB.
- **lwIP** (`MEM_LIBC_MALLOC 0`) → il proprio heap statico da `MEM_SIZE` più i pool `memp`.
  `mqtt_client_new()` alloca il client da qui.

L'occupazione **a runtime** dei due heap non è misurata in questo documento: va letta su HW con
`xPortGetMinimumEverFreeHeapSize()` e `mallinfo()` prima e dopo l'integrazione.

### 7.2 Stima dell'aggiunta

Stime a tavolino, da verificare su HW.

| Voce | Senza TLS | Con TLS | Dove finisce |
|---|---|---|---|
| Client MQTT lwIP (struct + ring buffer TX 1024 + buffer RX 128) | ~1,3 KB | ~1,3 KB | heap lwIP, o `.bss` se allocato staticamente |
| Aumento `MEM_SIZE` da 4 000 a ~12 000 (pbuf TX di discovery e stati) | +8 KB | +8 KB | `.bss` |
| Stack task bridge (1–2 K word) + TCB | 4–8 KB | 4–8 KB | heap FreeRTOS |
| Buffer payload discovery (uno alla volta) + topic | ~0,6 KB | ~0,6 KB | `.bss` |
| Buffer risposta AT verso `at/resp` + comando in ingresso | ~0,5 KB | ~0,5 KB | `.bss` |
| `MqttConfig` in RAM | ~0,2 KB | ~0,2 KB | heap FreeRTOS (con `Config`) |
| mbedTLS: buffer IN (16 KB default) + OUT (2 KB) + contesti | — | ~20–22 KB stabili | heap libc |
| mbedTLS: picco handshake (catena certificati, ECDHE/RSA) | — | +10–18 KB transitori | heap libc |
| CA del broker in RAM (`x509_crt` parsato) | — | ~1–2 KB | heap libc |
| Stack `tcpip_thread` da 1 024 a 2 048 word (handshake TLS) | — | +4 KB | heap FreeRTOS |
| **Totale stabile** | **~15–19 KB** | **~40–47 KB** | |
| **Totale di picco** | **~15–20 KB** | **~50–65 KB** | |

Conclusioni:

- **Senza TLS** l'aggiunta è circa il 4% della RAM; il vincolo vero è `MEM_SIZE` di lwIP, non la
  RAM totale.
- **Con TLS** il grosso va nell'heap libc, oggi nominalmente libero per circa 305 KB: il picco di
  circa 40 KB di mbedTLS ci sta con ampio margine, salvo usi non misurati dell'heap libc.
- Si può ridurre il buffer IN di mbedTLS a 4 KB (`MBEDTLS_SSL_IN_CONTENT_LEN 4096`) solo se il
  broker accetta l'estensione Max Fragment Length o se i messaggi in ingresso restano piccoli; da
  verificare con il broker reale. Risparmio: circa 12 KB.
- **Flash**: il codice aggiunto (client MQTT circa 6–8 KB, parte SSL/X.509 di mbedTLS circa
  60–100 KB) non è un problema: oggi `.text` + `.rodata` sono circa 1 MB su 4 MB.

## 8. Server Home Assistant e app mobile

| Installazione | Pro | Contro |
|---|---|---|
| **Home Assistant OS** (consigliata) su HA Green, Raspberry Pi 4/5, mini PC x86 o VM (Proxmox) | Add-on con un click: **Mosquitto broker** dallo store, integrazione MQTT configurata quasi da sola; backup e aggiornamenti integrati | Macchina o VM dedicata |
| **HA Container** (Docker) | Va bene se c'è già un server Docker | Niente add-on: Mosquitto (`eclipse-mosquitto`), backup e aggiornamenti da gestire a parte |
| HA Core / Supervised | — | Da evitare: deprecati da HA nel 2025 |

Configurazione del broker: un utente MQTT dedicato al dispositivo, con ACL limitate a `hhg/<sn>/#` e
`homeassistant/#`.

**App Android e iOS:** le app ufficiali **Home Assistant Companion** (gratuite, Android e
iOS/iPadOS, con supporto Wear OS e Apple Watch) parlano solo con il server HA, mai con il
dispositivo.

- Le entità MQTT compaiono come qualsiasi altra entità: dashboard, widget, controlli rapidi,
  notifiche tramite automazioni (es. "irrigazione terminata", "errore").
- Il firmware non contiene nulla di specifico per le app, e il dispositivo non è mai esposto su
  internet: parla solo con il broker in LAN.
- Accesso da fuori casa: **Home Assistant Cloud (Nabu Casa)**, a pagamento, che abilita anche
  Alexa e Google Assistant; oppure una VPN (Tailscale, WireGuard) o un reverse proxy con TLS.
- Apple Casa / Google Home: tramite HomeKit Bridge o Google Assistant (Nabu Casa). Il supporto al
  dominio `valve` in questi bridge **non è verificato**: in alternativa le zone si espongono come
  `switch`.

## 9. Pianificazione dell'implementazione

```mermaid
flowchart LR
    F0["F0 Spike HA<br/>0,5 g"] --> F5
    F1["F1 Driver MQTT<br/>2–3 g"] --> F3["F3 Canale AT<br/>0,5–1 g"]
    F2["F2 MqttConfig + AT+MQTT<br/>1–2 g"] --> F1
    F1 --> F5["F5 Bridge HA<br/>2–3 g"]
    F4["F4 API avvio manuale<br/>1–2 g"] --> F5
    F5 --> F6["F6 TLS<br/>1–2 g"]
    F3 --> F7["F7 Test HW + doc<br/>1–2 g"]
    F6 --> F7
```

Le stime sono indicative (giorni/persona), non basate su dati storici del progetto.

| Fase | Attività | File coinvolti | Fatto quando |
|---|---|---|---|
| **F0** Spike HA | HA OS + Mosquitto; pubblicare a mano i payload del §5 con `mosquitto_pub` e verificare le entità | nessuno | Le 4 valvole e i sensori compaiono in HA con i nomi attesi |
| **F1** Driver MQTT | Abilitare `pico_lwip_mqtt`; `MQTT_OUTPUT_RINGBUF_SIZE 1024`, `MEM_SIZE` ~12 000; trait + driver pico (connect, LWT, publish, subscribe, callback dati, riconnessione); driver emulatore | `CMakeLists.txt`, `lwipopts.h`, `traits/`, `drivers/pico/mqtt.rs`, `drivers/emulator/mqtt.rs`, `drivers/emulator/lwip.rs` | Connessione, publish e subscribe funzionano su emulatore e su HW verso Mosquitto |
| **F2** Configurazione | `MqttConfig` (serde come `NtpConfig`), password cifrata, `AT+MQTT`, test | `apps/config.rs`, `apps/config/tests.rs`, `apps/parser.rs`, `at_commands.md` | Config persistita in `config.json`, test verdi |
| **F3** Canale AT grezzo | Registrare `MQTT_CHANNEL`; `at/cmd` → `on_receive(Source::Mqtt)`; risposte su `at/resp` | `apps/parser.rs`, `apps/parser/tests.rs` | Login e comandi AT via MQTT funzionano; chiusa la nota del bug #9 |
| **F4** API avvio manuale | `start_manual(zone, minutes)` in `sprinkler`, coerente con lo scheduler e con `DisbursementForcedStop`; opzionale `AT+MAN`; collegare la schermata `manual.rs` | `apps/sprinkler.rs`, `apps/sprinkler/tests.rs`, `apps/screen_route/manual.rs` | Test: avvio, fine per timeout, stop forzato, conflitto con una schedule attiva |
| **F5** Bridge HA | Nuovo task: discovery, stati retained, `diag`, `next_run`, comandi entità, birth di HA, rimozione entità al factory reset | nuovo `apps/home_assistant.rs`, `apps.rs`, `apps/system_handler.rs` | In HA: apertura/chiusura zone, stato aggiornato entro 1 s, availability corretta a broker spento |
| **F6** TLS | `altcp_tls` + CA del broker; `TCPIP_THREAD_STACKSIZE` 2048; valutare `MBEDTLS_SSL_IN_CONTENT_LEN` | `drivers/pico/mqtt.rs`, `lwipopts.h`, `mbedtls_config.h`, `CMakeLists.txt` | Connessione su porta 8883 con verifica del certificato |
| **F7** Test HW e documentazione | Suite on-target; misura heap prima/dopo; prova di durata (ore) con riconnessioni; aggiornare documentazione | `at_commands.md`, `README.md`, `documents/open_bugs.md` | Suite HW verde, heap minimo misurato e annotato |

**Totale:** circa 9–15 giorni/persona. F0, F2 e F4 sono indipendenti e possono partire in parallelo.
F6 si può rimandare se il broker resta solo in LAN.

## 10. Rischi, punti aperti e assunzioni

- **Sicurezza:** i comandi delle entità HA arrivano senza login AT. La protezione dipende da
  credenziali, ACL e (se possibile) TLS del broker: chi può scrivere su `hhg/<sn>/zone/+/set` può
  aprire le valvole.
- **Semantica di `CLOSE`:** oggi `DisbursementForcedStop` chiude tutti i relè. Va deciso se
  `CLOSE` su una zona debba fermare solo quella zona (serve un'API nuova) o tutto.
- **Conflitto manuale/schedule:** va deciso cosa succede se HA apre una zona mentre è in corso una
  schedule (rifiuto, coda o precedenza al manuale).
- **Limite massimo dei minuti manuali:** da allineare a quello già usato dal firmware (nel §5 è 120
  come segnaposto).
- **Heap a runtime non misurato:** la stima del §7 assume che l'heap libc sia quasi libero; va
  verificato su HW prima di F6.
- **`MEM_SIZE` di lwIP:** con 4 000 byte il client MQTT e i pbuf TX possono esaurirlo; alzarlo è
  parte di F1.
- **Abbreviazioni e `device_class` di HA:** descritte in base alla documentazione HA nota, non
  verificate su una versione specifica: F0 serve proprio a questo.
- **Supporto `valve` in HomeKit Bridge / Google:** non verificato.
- **Stime di effort:** indicative, non basate su dati storici del progetto.
