# Shield hardware — Hi Happy Garden

Stato al 2027-01-02. Documento di progetto. Lo schema KiCad (fogli A3) e una prima bozza del PCB
con sbroglio automatico sono in `hardware/shield/` (§9). Il firmware non è ancora stato
modificato: i task sono descritti nel §8.

## 1. Sommario

Lo shield è la scheda principale del controller. Alimenta tutto da un trasformatore a 24 VAC e
porta la Raspberry Pi Pico 2 W su due strip femmina.

- **Alimentazione:** ingresso 24 VAC, che alimenta sia le elettrovalvole sia la Pico (5 V verso
  VSYS). Non c'è tensione di rete sulla scheda.
- **Uscite:** 4 zone più un'uscita per la valvola generale o il relè della pompa (MV), con
  relè sulla scheda pilotati da transistor.
- **Diagnostica nuova:** feedback reale dell'uscita di ogni zona, misura della corrente sul
  ritorno comune, protezione hardware dal corto, controllo della presenza dei 24 V.
- **Sulla scheda:** RTC DS3231 con batteria tampone.
- **Fuori dalla scheda:** pannello frontale (display, encoder, pulsante, LED RGB) su una scheda
  separata, collegata con un connettore a 12 poli.

Rispetto allo schema di sviluppo attuale (`documents/hw_scheme.drawio`, con modulo relè e moduli
RTC e display esterni) i pin esistenti non cambiano. Si aggiungono soltanto segnali sui GPIO liberi.

## 2. Valvole: standard di riferimento

Le centraline da rete usano elettrovalvole a **24 VAC, 50/60 Hz**, collegate con un filo per zona
e un ritorno comune (COM).

| Caratteristica | Valore tipico (da verificare sul datasheet delle valvole scelte) |
|---|---|
| Corrente di spunto | circa 0,3–0,45 A per alcune decine di ms |
| Corrente di mantenimento | circa 0,2–0,3 A |
| Resistenza della bobina | circa 20–60 Ω |

Le valvole bistabili (latching) a 9–12 VDC delle centraline a batteria **non sono supportate**:
richiederebbero un ponte H.

Il firmware irriga **una zona alla volta**: si attiva solo la testa della coda di erogazione
(`main/src/apps/sprinkler.rs:204`). Per questo basta un solo sensore di corrente sul ritorno
comune. Con la valvola generale accesa, la corrente massima normale è di circa 0,6 A.

## 3. Architettura

```
24 VAC ~A ─┬─ F1 (PTC logica) ─ TVS ─ ponte ─ C bulk ─┬─ buck 5 V ─ D Schottky ─ VSYS (Pico)
           │                                           ├─ partitore ─ GP28 (presenza 24 V)
           │                                           └─ (rail 5 V: bobine relè, sensore Hall, LM393)
           │
           └─ F2 (PTC valvole) ─ K5 (generale) ─┬─ MV
                                                ├─ K1 ─ Z1 ─┐
                                                ├─ K2 ─ Z2 ─┤  valvole
                                                ├─ K3 ─ Z3 ─┤
                                                └─ K4 ─ Z4 ─┘
24 VAC ~B ──────────────────── sensore Hall ─────────────────── COM
```

- I contatti dei relè commutano direttamente i 24 VAC grezzi. Il ponte raddrizzatore alimenta
  solo la logica.
- **Due PTC separati:** F1 protegge la logica, F2 le valvole. Con un solo PTC, un corto su una
  valvola lo farebbe scattare togliendo l'alimentazione anche alla Pico, che non potrebbe più né
  reagire né segnalare il guasto.
- **K5** fa due cose: taglia l'alimentazione di tutte le zone (è l'unico modo per fermare
  l'acqua se un relè di zona resta incollato) e alimenta l'uscita MV per la valvola generale
  o la pompa.
- Il lato a 24 VAC dei carichi **non è riferito al GND della logica**. Per questo feedback e
  misura di corrente sono isolati (optoisolatori e sensore a effetto Hall).

## 4. Alimentazione

| Rail | Sorgente | Carichi | Note |
|---|---|---|---|
| 24 VAC | trasformatore esterno | valvole, ponte | trasformatore di sicurezza (EN 61558), 24 VAC, almeno 1 A (24 VA) |
| DC bus | ponte + C bulk | buck, partitore GP28 | circa 34 V nominali, fino a circa 40 V con la rete alta |
| 5 V | buck | VSYS (tramite Schottky), bobine dei relè, sensore Hall, LM393 | buck con **ingresso di almeno 60 V**, 1,5–2 A |
| 3V3 | `3V3_OUT` della Pico (pin 36) | DS3231, pull-up, pannello frontale | carico stimato < 100 mA |

Il datasheet della Pico raccomanda di tenere sotto i 300 mA il carico sul pin `3V3_OUT`.

- **Alimentazione della Pico:** il 5 V entra in VSYS (pin 39) attraverso uno Schottky (SS14 o
  MBR120, come nello schema di sviluppo). Così la Pico resta collegabile via USB per debug
  anche con lo shield alimentato: il diodo VBUS→VSYS interno alla Pico e lo Schottky dello
  shield fanno da OR-ing.
- **Buck: TPS54360B** (ingresso 4,5–60 V), non sincrono, con diodo B360. L'LM2596 originale
  arriva solo a 40 V: troppo poco con un trasformatore a vuoto. Dimensionamento nel §4.1.
- **Protezioni d'ingresso:** PTC F1 da 0,5 A per la logica e F2 da 1,1 A per le valvole
  (correnti di mantenimento), entrambi con tensione nominale di almeno 60 V. F1 è in formato 1812,
  F2 in 2920: nel formato 1812 i PTC da 1,1 A arrivano al massimo a 33 V (§9.2). TVS bidirezionale
  SMBJ40CA sul lato logica. Il picco a rete alta è di circa 37 V (24 VAC + 10 %), quindi la TVS
  deve avere una tensione di lavoro di almeno 40 V. Il condensatore bulk è da 470 µF 63 V.
- **Reset:** pulsante su RUN (pin 30) verso GND, utile in banco.

### 4.1 Dimensionamento del buck

Calcolato con le equazioni della procedura di progetto del datasheet TI **SLVSBB4G**
(§8.2.2, numeri di equazione tra parentesi). Il componente montato è il TPS54360**B**, che ha gli
stessi parametri usati qui (formula di RT, gm, limite di corrente): i valori non cambiano. Costanti dal datasheet: V_REF 0,8 V,
gm_ea 350 µA/V, gm_ps 12 A/V, tempo di on minimo 135 ns.

Ipotesi di progetto: V_OUT 5 V, I_OUT massima **1,5 A** (carico stimato circa 0,8 A, vedi
bilancio), V_IN massima di progetto **45 V** (DC bus a vuoto circa 42 V), V_IN minima 20 V,
f_SW 400 kHz, diodo 0,7 V, DCR dell'induttore 50 mΩ (ipotesi).

| Grandezza | Calcolo | Scelta |
|---|---|---|
| Frequenza massima | (25) 706 kHz e (26) 1018 kHz anche a 60 V | 400 kHz, ampio margine |
| RT | (27) 101756 / 400^1,008 = 242,5 kΩ | **243 kΩ** |
| Partitore FB | (42) R_HS = R_LS × (V_OUT − 0,8) / 0,8 | **52,3 kΩ / 10 kΩ 1 %** → 4,98 V |
| Induttore | (28) L_min = 24,7 µH a 45 V con K_IND 0,3 | **33 µH** (il 22 µH di prima era troppo piccolo) |
| Ripple dell'induttore | (29) 0,34 A a 45 V, 0,28 A a 20 V (deve restare > 0,15 A) | ok |
| Picco nell'induttore | (31) 1,67 A | Isat ≥ 5,5 A consigliata dal datasheet (limite di corrente del TPS54360), minimo assoluto > 1,7 A. SRP1265A-330M: Isat 11 A, DCR 48 mΩ tipica |
| C_OUT per gradino di carico | (32) > 25 µF (gradino 1 A, 4 %) | |
| C_OUT per sovraelongazione | (33) > 32,4 µF (da 1,5 A a 0,5 A) | |
| C_OUT per ripple | (34) > 4,2 µF; ESR (35) < 74 mΩ | |
| C_OUT scelto | 2 × 47 µF 10 V X5R/X7R; 58,3 µF effettivi e 2,5 mΩ come nell'esempio TI | **2 × 47 µF 10 V** |
| C_IN | almeno 3 µF effettivi X5R/X7R, tensione > V_IN max (§8.2.2.6) | **2 × 4,7 µF 100 V** in 1210 (C3, C22) |
| Polo del modulatore | (44) 1,5 A / (2π × 5 V × 58,3 µF) = 819 Hz | |
| Zero dell'ESR | (45) 1 / (2π × 2,5 mΩ × 58,3 µF) = 1092 kHz | |
| Frequenza di crossover | (46) 29,9 kHz, (47) 12,8 kHz → si usa la minore | **f_co 12,8 kHz** |
| R_COMP (R2) | (48) (2π f_co C_OUT / gm_ps) × (V_OUT / (V_REF gm_ea)) = 6,98 kΩ | **6,98 kΩ** |
| C_COMP (C5) | (49) 1 / (2π R_COMP f_p) = 27,8 nF | **27 nF** (zero a 845 Hz) |
| C_P (C6) | (50) 20,9 pF, (51) 114 pF → si usa la maggiore | **120 pF** (polo a 190 kHz) |
| BOOT (C4) | 0,1 µF ceramico tra BOOT e SW (§8.2.2.7) | 100 nF |
| EN | aperto: il convertitore parte quando VIN supera l'UVLO (§7.4.1) | nessun componente |

- Il datasheet avverte che questo metodo ignora la compensazione di pendenza interna, quindi il
  crossover reale sarà un po' più basso di quello calcolato. **Da verificare sul banco** con un
  gradino di carico, o con una misura di guadagno e fase del loop.
- La capacità effettiva di C7 e C8 dipende dal componente scelto (curva di derating DC del
  costruttore). Se è molto diversa da 58,3 µF vanno ricalcolati (44)–(51).
- Il diodo B360 (60 V, 3 A) soddisfa il requisito di tensione inversa ≥ V_IN max e di corrente di
  picco > corrente massima nell'induttore (§8.2.2.5).

### Bilancio del 5 V (stima)

| Carico | Corrente |
|---|---|
| Pico 2 W con WiFi attivo | qualche centinaio di mA di picco (da misurare) |
| Bobina relè 5 V | circa 70–90 mA ciascuna; normalmente 2 attive (zona + K5) |
| Sensore Hall + LM393 | circa 15 mA |
| 3V3 (DS3231, pannello, LED) | < 100 mA, preso attraverso il regolatore della Pico |

Con un buck da 1,5 A c'è margine anche con tutti e 5 i relè eccitati per un guasto.

## 5. Blocchi funzionali

### 5.1 Pilotaggio dei relè (K1–K5)

GPIO → 1 kΩ → base di un NPN (MMBT2222A), più 10 kΩ dalla base a GND, per avere il relè
spento durante reset e flash. Diodo 1N4148W in antiparallelo alla bobina. Relè SRD-05VDC-SL-C
(bobina a 5 V; le valvole assorbono < 0,5 A). Opzionale: un LED per relè.

Piedinatura **verificata** sul datasheet Sanyou SRD (V3.2, pagina 3: schema dei collegamenti e
foratura "1c", vista dal basso), confrontandolo con il footprint KiCad
`Relay_SPDT_SANYOU_SRD_Series_Form_C` (vista dall'alto, quindi specchiata):

| Pad | Posizione nel footprint | Foro | Funzione |
|---|---|---|---|
| 1 | (0; 0) | Ø1,3 | comune |
| 2, 5 | (1,95; ±6) | Ø1,0 | bobina |
| 3 | (14,15; +6,05) | Ø1,3 | NO (usato per le uscite) |
| 4 | (14,2; −6) | Ø1,3 | NC (non collegato) |

Interassi del datasheet: comune–bobina 2,0 mm, bobina–contatti 12,2 mm, file a ±6 mm. Gli scarti
del footprint (0,05 mm) rientrano nella tolleranza di foratura dichiarata (0,1 mm). Il relè
Songle SRD-05VDC-SL-C ha lo stesso package; se si usa quello, conviene un controllo sul suo
datasheet.

Su ogni uscita di zona e su MV: varistore o TVS verso COM, contro i picchi delle bobine delle
valvole.

### 5.2 Feedback delle zone (FB0–FB3)

Un LTV-814S (ingresso bidirezionale, va bene in AC; versione SMD) per zona, collegato tra l'uscita della zona
(**dopo** il contatto del relè) e COM.

- **Ingresso:** circa 6,8 kΩ in serie (circa 5 mA al picco). Dissipa circa 0,1 W, quindi
  serve una resistenza da almeno 0,5 W oppure due da 3,3 kΩ in serie.
- **Uscita:** collettore con pull-up da 10 kΩ a 3V3 e condensatore da 1 µF verso GND. La
  costante di tempo di circa 10 ms spiana gli impulsi a 100 Hz del passaggio per lo zero.
  Segnale **attivo basso**.
- **Perché sull'uscita e non su un contatto ausiliario:** così si rilevano anche contatti
  bruciati e relè che non scattano. Se la valvola è scollegata il feedback resta valido (c'è
  tensione) ma la corrente è nulla: le due misure insieme distinguono i guasti (§7).

### 5.3 Misura della corrente (GP26 / ADC0)

Sensore a effetto Hall bipolare **ACS724, versione ±5 A** (circa 400 mV/A, alimentato a 5 V),
sul ritorno COM. Misura la corrente di tutte le zone e di MV.

- L'uscita va da 0,5 a 4,5 V, centrata a circa 2,5 V. I pin ADC dell'RP2350 **non tollerano
  5 V**: serve un partitore circa ×0,66 (0,33–2,97 V) più un filtro anti-aliasing RC (taglio
  attorno a 1 kHz).
- Il firmware campiona per esempio 100 ms (5 periodi a 50 Hz) e calcola il valore efficace,
  sottraendo l'offset misurato a riposo.
- La massa analogica (partitori e filtri verso l'ADC) è una net `AGND` separata, collegata ad
  AGND della Pico (pin 33) e unita a GND in un solo punto con un net tie (NT1).

### 5.4 Protezione hardware dal corto (GP27)

Comparatore a finestra con LM393 sull'uscita del sensore Hall: la corrente è alternata, quindi
servono due soglie simmetriche attorno al centro.

- **Soglie:** dal partitore sul 5 V, quindi raziometriche rispetto al sensore. Con un intervento
  a circa 1,5 A di picco (±0,6 V) le soglie stanno attorno a 1,9 V e 3,1 V; da tarare.
- **Uscite:** open-collector in wired-OR, con pull-up da 10 kΩ a **3V3**. Segnale `OcFault`
  **attivo basso**, in interrupt sul fronte di discesa.
- Interviene molto prima del polling sull'ADC. Il PTC d'ingresso resta l'ultima protezione.

### 5.5 Presenza dei 24 V (GP28 / ADC2)

Partitore sul DC bus (per esempio 100 kΩ / 8,2 kΩ: circa 2,6 V a 34 V), con condensatore di
filtro e clamp verso 3V3 (BAT54S).

### 5.6 RTC (I2C0)

DS3231SN sulla scheda (SO-16W, ±2 ppm), indirizzo 0x68, portabatteria CR2032. Nello schema usa
il simbolo KiCad `Timer_RTC:DS3231M`, che ha la stessa piedinatura SO-16; il valore è DS3231SN# (con il
`#`: il codice senza è fuori produzione). Pull-up da 4,7 kΩ su
GP16/GP17. La EEPROM AT24C32 dei moduli commerciali non serve: il firmware non la usa.

### 5.7 Connettore del pannello frontale (J_PANEL)

Connettore a 12 poli (IDC 2×6 a passo 2,54 mm con chiave) verso la scheda del pannello. Gli 11
segnali più un secondo GND, alternato alle linee I2C.

| Pin | Segnale | Pin | Segnale |
|---|---|---|---|
| 1 | 3V3 | 2 | GND |
| 3 | I2C1 SDA (GP2) | 4 | I2C1 SCL (GP3) |
| 5 | GND | 6 | LedRed (GP13) |
| 7 | LedGreen (GP14) | 8 | LedBlue (GP15) |
| 9 | Btn (GP18) | 10 | EncoderBtn (GP19) |
| 11 | EncoderCCW (GP20) | 12 | EncoderCW (GP21) |

Polarità imposte dal firmware (`main/src/drivers/pico/gpio.rs:99-113`):

- I pulsanti (GP18, GP19) hanno il pull-up: il pulsante chiude verso **GND**.
- I canali dell'encoder (GP20, GP21) hanno il pull-down: il comune dell'encoder va a **3V3**.

I pull-up da 4,7 kΩ di I2C1 stanno sullo shield. Le resistenze in serie al LED RGB (220 Ω nello
schema di sviluppo) vanno sulla scheda del pannello.

### 5.8 Montaggio della Pico e debug

- **Due strip femmina 1×20 a passo 2,54 mm**, con le file a 17,78 mm (700 mil). Gli zoccoli ZIF
  DIP (300/600 mil) non vanno bene.
- Il connettore SWD a 3 pin della Pico 2 W, sul lato corto, deve restare accessibile: niente
  componenti alti né bordo della scheda in quella zona.
- Opzionale: connettore a 3 poli per UART0 (GP0/GP1 + GND), per la console AT.

### 5.9 Morsetti (passo 5,08 mm)

| Morsetto | Poli |
|---|---|
| J_PWR | ~A, ~B (24 VAC) |
| J_VALVES | Z1, Z2, Z3, Z4, MV, COM |

## 6. Mappa dei pin

Numeri di pin fisici della Pico 2 W in vista dall'alto. **In grassetto i segnali nuovi.**

| Pin | GPIO | Segnale | Direzione | Note |
|---|---|---|---|---|
| 1 | GP0 | UART0 TX | uscita | 115200 8N1 |
| 2 | GP1 | UART0 RX | ingresso | |
| 4 | GP2 | I2C1 SDA | open-drain | pannello, SH1106 a 0x3C |
| 5 | GP3 | I2C1 SCL | open-drain | |
| 6 | GP4 | **MasterRelay (K5)** | uscita | attivo alto |
| 7 | GP5 | libero | | |
| 9 | GP6 | Relay0 (K1, zona 1) | uscita | attivo alto |
| 10 | GP7 | Relay1 (K2, zona 2) | uscita | attivo alto |
| 11 | GP8 | Relay2 (K3, zona 3) | uscita | attivo alto |
| 12 | GP9 | Relay3 (K4, zona 4) | uscita | attivo alto |
| 14 | GP10 | **RelayFb0** | ingresso | attivo basso |
| 15 | GP11 | **RelayFb1** | ingresso | attivo basso |
| 16 | GP12 | **RelayFb2** | ingresso | attivo basso |
| 17 | GP13 | LedRed | PWM | pannello |
| 19 | GP14 | LedGreen | PWM | pannello |
| 20 | GP15 | LedBlue | PWM | pannello |
| 21 | GP16 | I2C0 SDA | open-drain | DS3231 a 0x68 |
| 22 | GP17 | I2C0 SCL | open-drain | |
| 24 | GP18 | Btn | ingresso, pull-up | pannello |
| 25 | GP19 | EncoderBtn | ingresso, pull-up | pannello |
| 26 | GP20 | EncoderCCW | ingresso, pull-down | pannello |
| 27 | GP21 | EncoderCW | ingresso, pull-down | pannello |
| 29 | GP22 | **RelayFb3** | ingresso | attivo basso |
| 30 | RUN | pulsante di reset | | |
| 31 | GP26 / ADC0 | **ValveCurrent** | analogico | sensore Hall tramite partitore |
| 32 | GP27 | **OcFault** | ingresso, interrupt | attivo basso, comparatore LM393 |
| 33 | AGND | massa analogica | | |
| 34 | GP28 / ADC2 | **SupplySense** | analogico | DC bus tramite partitore |
| 36 | 3V3_OUT | rail 3V3 | | < 300 mA |
| 39 | VSYS | ingresso 5 V | | tramite Schottky |
| 3, 8, 13, 18, 23, 28, 38 | GND | | | |

Non disponibili, perché collegati internamente al CYW43: GP23, GP24, GP25, GP29.
Restano interni: Cyw43Led (WL_GPIO0) e InternalTemp (ADC4).

## 7. Logica di errore delle zone

Ogni zona ha un proprio stato di guasto. Le soglie sono configurabili; i valori di partenza
vanno tarati sulle valvole reali.

| Guasto | Condizione | Reazione | Livello di pericolo |
|---|---|---|---|
| **Corto** | `OcFault` attivo, oppure corrente efficace > circa 1 A dopo lo spunto (finestra di 150–300 ms dall'accensione) | spegne la zona e K5, zona in guasto **bloccante**, si salta alla zona successiva | `ZONE` (2) — `Short` |
| **Circuito aperto** | zona accesa e corrente < circa 50 mA dopo lo spunto | avviso; l'irrigazione continua | `WARNING` (1) — `OpenCircuit` |
| **Relè non chiude** | comando ON, feedback inattivo dopo l'antirimbalzo (circa 100 ms) | zona in guasto, si salta alla successiva | `ZONE` (2) — `NoClose` |
| **Relè incollato** | comando OFF, feedback ancora attivo, oppure corrente > soglia a riposo con nessuna zona accesa | **apre K5**, errore critico, irrigazione sospesa | `SYSTEM` (3) — `ZoneWelded` / `RestCurrent` |
| **24 V assente** | `SupplySense` sotto soglia | partenze sospese; nessuna zona in guasto | `SYSTEM` (3) — `NoSupply`: ritornato da `set_relay_state`, non salvato, nessun reset |

Regole:

- Un guasto bloccante non si azzera da solo: serve un reset manuale (pannello, comando AT o
  Home Assistant).
- Il corto ha priorità sugli altri guasti: in corto la tensione sull'uscita crolla, quindi
  anche il feedback va inattivo.
- Il controllo del relè incollato gira anche a riposo, a intervalli regolari.
- L'avviso di circuito aperto deve tenere conto di MV, che passa dallo stesso sensore: va
  confrontato con la corrente misurata con solo K5 acceso.

#### Livelli di criticità nel firmware

I guasti sono un solo enum, `ZoneFault` (`main/src/traits/relays.rs`). Ogni valore è
un solo bit, lo stesso di `ErrorFlag`; il livello di criticità non si ricava dal valore, lo
assegna la tabella di `ZoneFault::level()`:

| Livello | Guasti (valore) | Reazione |
|---|---|---|
| `WARNING` (1) | `OpenCircuit` (0x200) | avviso sulla zona, l'irrigazione continua; si aggiorna a ogni accensione |
| `ZONE` (2) | `Short` (0x400), `NoClose` (0x800) | la zona è rifiutata fino al reset; le altre zone partono |
| `SYSTEM` (3) | `RestCurrent` (0x1000), `ZoneWelded` (0x2000), `MasterShort` (0x4000), `Overcurrent` (0x8000), `MasterWelded` (0x10000) | ogni zona è rifiutata fino al reset, prima ancora di toccare K5 |

- `WARNING` e `ZONE` sono salvati per zona, `SYSTEM` in un unico latch globale che conserva il
  primo guasto. `Relays::fault(zone)` restituisce il guasto di sistema, se presente, altrimenti
  quello della zona.
- `ZoneWelded` non indica la zona incollata: la zona compare solo nel log.
- `set_relay_state` ritorna anche valori che non vengono salvati e non chiedono un reset. Hanno
  comunque un livello: `WARNING` per `UnhandledError` (0x10) e `NotAllZonesAreOff` (0x100),
  `ZONE` per `NotZoneRelay` (0x20) e `GPIOFail` (0x40), `SYSTEM` per `NoSupply` (0x80).
- `MasterShort` (corto di MV con solo K5) e `Overcurrent` (`OcFault` senza zone chiuse) non sono
  nella tabella del §7: sono scelte del firmware, da confermare.
- Reset manuale: `Relays::reset_zone(zone)` azzera il guasto della zona, ma un guasto `SYSTEM`
  resta; `Relays::reset_faults()` azzera tutto. Pannello, comando AT e Home Assistant non le
  chiamano ancora (`documents/todo.md`, punti 1a–1c).

### 7.1 Sequenze di comando e lettura dei segnali

Guida per il firmware che implementa le regole del §7. Le polarità vengono da `GPIO_CONFIGS`
(`main/src/drivers/pico/gpio.rs`) e dal §6. Le soglie in conteggi ADC sono calcolate dai valori
nominali dei §5.3–5.5 e vanno **tarate sul banco**. Le scelte non previste dal §7 sono segnate
come **[proposta]**.

#### Segnali

| Segnale | GPIO | Lettura firmware | A riposo | Attivo | Note |
|---|---|---|---|---|---|
| `RelayMaster` (K5) | GP4, uscita | `Gpio::shared().write(&RelayMaster, 1/0)` | 0 = aperto | 1 = alimenta il bus valvole e l'uscita MV | Senza K5 nessuna zona riceve tensione |
| `Relay0..3` (K1–K4) | GP6–9, uscita | `write(&RelayN, 1/0)` | 0 | 1 = contatto chiuso | Attivi alti |
| `RelayFb0..3` | GP10, 11, 12, 22 | `read(&RelayFbN)? → u32` | **1** (pull-up 10 kΩ) | **0 = tensione presente sull'uscita della zona** | Attivo basso. Filtro RC da circa 10 ms: aspettare circa 100 ms prima di fidarsi della lettura |
| `OcFault` | GP27 | `read(&OcFault)?` oppure `set_interrupt(&OcFault, FallingEdge, true, isr)` | **1** | **0 = corto** (più di circa 1,5 A di picco) | Attivo basso, comparatore hardware: interviene prima dell'ADC |
| `ValveCurrent` | GP26 / ADC0 | `read(&ValveCurrent)? → 0..4095` | circa **2048** (offset, 0 A) | oscilla attorno all'offset a 50 Hz | Va campionato per circa 100 ms per calcolare il valore efficace (RMS) |
| `SupplySense` | GP28 / ADC2 | `read(&SupplySense)? → 0..4095` | circa **3200** (DC bus a 34 V) | sotto soglia = 24 V assenti | Partitore 100 kΩ / 8,2 kΩ |

#### Conversione dei valori ADC

Ipotesi: ADC a 12 bit con riferimento 3,3 V, quindi 1 LSB vale 0,806 mV.

**Corrente (`ValveCurrent`).** L'ACS724 ±5 A dà 400 mV/A; con il partitore ×0,66 la sensibilità
diventa **264 mV/A, cioè circa 328 conteggi/A**. Il centro è a 1,65 V (circa 2048 conteggi) e il
campo utile va da circa 410 a 3686 conteggi (±5 A).

| Corrente RMS | Conteggi RMS (offset sottratto) |
|---|---|
| 50 mA (soglia del circuito aperto) | circa **16** |
| 0,2–0,3 A (una valvola, mantenimento) | circa 66–98 |
| 0,6 A (zona più MV) | circa 197 |
| 1 A (soglia del corto) | circa **328** |

**Tensione (`SupplySense`).** Il partitore ha rapporto 0,0758, quindi circa **94 conteggi per
volt** di DC bus.

| DC bus | Conteggi |
|---|---|
| 34 V nominali | circa 3200 |
| 20 V (ingresso minimo di progetto del buck, §4.1): soglia **[proposta]** | circa **1880** |
| oltre 43,5 V | satura a 4095 (clamp verso 3V3) |

#### Accensione di una zona (esempio: Relay0)

| # | Azione | Attesa | Verifica | Se fallisce |
|---|---|---|---|---|
| 0 | **Calibrazione dell'offset**, con tutti i relè aperti | campionamento di 100 ms | La media di `ValveCurrent` è l'offset (circa 2048); l'RMS attorno all'offset è circa 0 | RMS sopra circa 16 conteggi a riposo: **relè incollato**. Aprire K5, errore critico |
| 1 | Controlli preliminari | – | `SupplySense` ≥ soglia, `OcFault` = 1, tutti i `RelayFbN` = 1 | 24 V assenti: partenza sospesa, nessuna zona in guasto. `OcFault` = 0: non partire, errore critico |
| 2 | **`RelayMaster` = 1** | circa 100 ms | Tutti i `RelayFbN` **ancora a 1** (K5 da solo non alimenta nessuna zona). Salvare la corrente RMS, che è solo quella di MV, come base per il controllo di circuito aperto | Un `RelayFbN` = 0: **zona N incollata**. `RelayMaster` = 0, errore critico, irrigazione sospesa |
| 3 | **`Relay0` = 1** | circa 100 ms (antirimbalzo del feedback) | `RelayFb0` = **0**; gli altri `RelayFbN` = 1 | `RelayFb0` = 1: **il relè non chiude** (o il contatto è bruciato). `Relay0` = 0, zona in guasto, si passa alla successiva |
| 4 | Fine dello spunto | 150–300 ms dal passo 3 | RMS della corrente, meno la base di MV, tra circa 16 e circa 328 conteggi | Oltre circa 328: **corto**. `Relay0` = 0 e `RelayMaster` = 0, guasto bloccante, si passa alla zona successiva. Sotto circa 16: **circuito aperto**, solo un avviso, l'irrigazione continua |
| 5 | Durante l'irrigazione (polling periodico più l'interrupt) | ogni ciclo | `OcFault` = 1, `RelayFb0` = 0, RMS nella finestra, `SupplySense` sopra soglia | Come ai passi 3 e 4. Con `SupplySense` basso il feedback cade da solo: **non** è un guasto del relè |

#### Spegnimento e cambio di zona

| # | Azione | Attesa | Verifica | Se fallisce |
|---|---|---|---|---|
| 1 | **`Relay0` = 0**, K5 resta acceso | circa 100 ms | `RelayFb0` = **1** | Ancora a 0: **relè incollato**. `RelayMaster` = 0 subito, errore critico |
| 2a | C'è un'altra zona da irrigare | – | Si riparte dal passo 3 dell'accensione; K5 resta acceso | – |
| 2b | È l'ultima zona: **`RelayMaster` = 0** | circa 100 ms | Corrente RMS circa 0 | Corrente ancora presente: **K5 incollato**, errore critico (non c'è altro modo di togliere tensione alle valvole) |

Si spegne la zona prima di accendere la successiva, come fa già `Sprinkler::step`. Così una
zona incollata viene rilevata al passo 1, mentre K5 alimenta ancora il bus.

#### Eventi asincroni

| Evento | Rilevamento | Reazione |
|---|---|---|
| **Corto** | ISR sul fronte di discesa di `OcFault`. Nella ISR solo `set_from_isr` su un EventGroup, nessun I/O | Nel task: zona e K5 a 0, guasto bloccante (serve il reset manuale), si passa alla zona successiva. Ha priorità sugli altri guasti |
| **24 V assenti** | `SupplySense` sotto soglia, in polling (per esempio ogni secondo) | Partenze sospese; i feedback a 1 non sono un guasto del relè |
| **Relè incollato a riposo** **[proposta]** | Periodicamente, con tutto spento: corrente RMS circa 0 | Con K5 aperto un relè di zona incollato **non si vede dal feedback**, perché il bus non è alimentato: lo rileva il passo 2 dell'accensione |
| **K5 incollato** **[proposta, opzionale]** | All'avvio, con K5 = 0: accendere una zona per circa 100 ms e verificare che il suo `RelayFbN` resti a 1 | `RelayFbN` = 0: K5 incollato. Il controllo apre per un attimo la valvola di quella zona |

#### Guasti per evento

| Evento | Costante | Cosa succede |
|---|---|---|
| Corrente a riposo con tutti i relè aperti (accensione, passo 0) | `RestCurrent` | K5 aperto, tutte le zone bloccate fino al reset |
| 24 V assenti (accensione, passo 1) | `NoSupply` | partenza sospesa; ritornato, non salvato: nessun reset quando i 24 V tornano |
| `OcFault` = 0 a riposo (accensione, passo 1) | `Overcurrent` | partenza rifiutata, tutte le zone bloccate fino al reset |
| Zona viva senza comando con K5 chiuso (accensione, passi 2–3; spegnimento, passo 1) | `ZoneWelded` | K5 aperto, tutte le zone bloccate fino al reset |
| `OcFault` = 0 con solo K5 acceso (accensione, passo 2) | `MasterShort` | K5 aperto, tutte le zone bloccate fino al reset |
| Feedback della zona inattivo dopo il comando ON (accensione, passo 3) | `NoClose` | zona bloccata fino al reset, si passa alla successiva |
| `OcFault` = 0 o corrente > 1 A con la zona accesa (accensione, passi 3–4; ISR) | `Short` | zona e K5 aperti, zona bloccata fino al reset, si passa alla successiva |
| Corrente < 50 mA con la zona accesa (accensione, passo 4) | `OpenCircuit` | solo avviso, l'irrigazione continua |
| `OcFault` scattato con nessuna zona chiusa (ISR) | `Overcurrent` | K5 aperto, tutte le zone bloccate fino al reset |
| Zona viva con K5 comandato aperto (accensione, passo 1): incollati sia K5 sia il relè della zona | `MasterWelded` | K5 incollato: nessun modo di togliere tensione alle valvole, tutte le zone bloccate fino al reset |
| Corrente dopo l'apertura di K5 (spegnimento, passo 2b) | `MasterWelded` | K5 incollato: nessun modo di togliere tensione alle valvole, tutte le zone bloccate fino al reset |

#### Stato del firmware (2026-12-23)

Branch `feat/relay_feedback`, lavoro in corso.

- **Fatto:**
  - `Relays::set_relay_state` (`main/src/drivers/relays.rs`) accetta solo i relè di zona
    (`NotZoneRelay` per il resto) e ritorna `Result<(), ZoneFault>`. K5 è comandato solo da `Relays`.
  - Prima di toccare K5 rifiuta l'accensione di una zona con un guasto di livello ≥ `ZONE`.
  - L'accensione (`set_state_true`) segue i passi 0–4 del §7.1. Lo spegnimento
    (`set_state_false`) segue i passi 1 e 2b.
  - Logica di feedback scelta da `FaultBackEnabled` (GP5, pull-down): basso = attiva; alto = nessun
    controllo del §7 e K5 mai comandato.
  - ISR su `OcFault`: apre K5 direttamente (`open_master_from_isr`) e alza `Overcurrent` in
    `RelaySignal`. `settle_trip()` lo attribuisce alla zona chiusa (`Short`); senza zone chiuse
    resta un guasto di sistema.
  - Stato in `RelaySignal`: i bit `relay` sono i relè comandati chiusi (K5 compreso), i guasti
    sono salvati per zona, più quelli senza zona. `reset_zone()` e `reset_faults()` non toccano
    i bit dei relè.
  - K5 si apre allo spegnimento dell'ultima zona chiusa (passo 2a).
  - `turn_off_all_relays` spegne le 4 zone tramite `set_relay_state`. `Sprinkler::switch_relay`
    passa da `Relays::set_relay_state`.
- **Da fare (TODO nel codice):**
  - Molti ritorni sono ancora `UnhandledError` invece del guasto o di `GPIOFail`.
  - Passo 5 (controllo durante l'irrigazione) non implementato.
- `RelayFb*` e `OcFault` sono configurati `NoPull` perché il pull-up è sullo shield. Sulla scheda
  di sviluppo (modulo relè, senza shield) questi pin restano flottanti e leggono valori casuali:
  per lavorarci prima dello shield va abilitato il pull-up interno.
- Emulatore: il lato valvole dello shield è un modello (`main/src/drivers/emulator/shield.rs`)
  che reagisce ai relè. Una zona è viva solo con K5 chiuso, il suo relè chiuso e `SupplySense`
  ≥ 1880; `SupplySense` vale 3200 se non impostato. `ValveCurrent` è una sinusoide a 50 Hz
  attorno a 2048, con 300 mA per valvola e per MV (spunto ×2,5 per 150 ms). I guasti del §7 si
  iniettano per carico dal control socket: `fault <master|1-4> short|open|noclose|welded|none`,
  `load`, `supply on|off`, `shield reset`; `fb`, `valve` e `oc` restano come forzature manuali.
  `scripts/hhg-emulator-cli.sh scenario <nome> [zona]` applica gli scenari già pronti
  (`scenario list`).

## 8. Lavoro firmware necessario

- **GPIO:** aggiungere a `GpioPeripheral` e a `GPIO_CONFIGS` (`main/src/drivers/pico/gpio.rs`)
  `MasterRelay`, `RelayFb0..3`, `OcFault` (interrupt), `ValveCurrent` (ADC0) e `SupplySense`
  (ADC2); aumentare `GPIO_CONFIG_SIZE`.
- **Relays:** gestire K5 insieme alla zona e leggere lo stato reale da `RelayFb*`.
- **Misura:** campionamento ADC e calcolo del valore efficace; calibrazione dell'offset a riposo.
- **Sprinkler:** stato di guasto per zona e regole del §7; salto della zona in guasto nella coda
  di erogazione.
- **Interfacce:** stato dei guasti sul LED RGB e sul display, comando AT per leggerli e
  azzerarli, entità diagnostiche verso Home Assistant (vedi `home_assistant_integration.md`).
- **Emulatore:** stessi segnali nella board emulata, per poter iniettare feedback, corrente e
  `OcFault` dal control socket.
- **Test:** test unitari della logica di guasto (dipende solo dagli ingressi, quindi è
  testabile sull'host) e test su hardware con carico reale.

## 9. Schema KiCad

Il progetto è in `hardware/shield/` (`hhg-shield.kicad_pro`, KiCad 9). Lo schema è gerarchico,
tutto in fogli A3:

| Pagina | File | Contenuto |
|---|---|---|
| 1 | `hhg-shield.kicad_sch` | radice: i quattro fogli, il loro contenuto e le net globali di ciascuno |
| 2 | `power.kicad_sch` | ingresso 24 VAC e protezioni, ponte, buck 5 V, OR-ing su VSYS |
| 3 | `mcu.kicad_sch` | Pico 2 W, reset, RTC, connettori pannello e UART, fori |
| 4 | `outputs.kicad_sch` | relè K1–K5 con driver, morsetto J2 con TVS, feedback LTV-814S |
| 5 | `sensing.kicad_sch` | ACS724, comparatore a finestra LM393, presenza 24 V |

Le net usate su più fogli hanno etichette globali; le altre sono locali al foglio e sul PCB
compaiono come `/Foglio/NOME` (per esempio `/Outputs/Z1`). I nomi delle net seguono `GpioPeripheral` del firmware (`RELAY0..3`, `RELAY_MASTER`, `FB0..3`, `I_SENSE`,
`OC_FAULT_N`, `SUP_SENSE`). I terminali verso le valvole sono `Z1..Z4`, `VALVE_BUS` (MV) e
`VALVE_COM`.

Lo schema è generato da `hardware/shield/scripts/gen_schematic.py`, che scrive anche la netlist
attesa in `scripts/expected_nets.tsv`. Il generatore non sovrascrive lo schema senza `--force`:
dopo le prime modifiche a mano in KiCad, il riferimento è lo schema e non lo script.

Verifica: ERC di `kicad-cli` senza errori né warning; la netlist esportata da KiCad coincide con
quella attesa su tutti i 331 pin, senza net con un solo pin, ed è identica pin per pin a quella
della prima bozza su foglio unico.

### PCB (piazzamento, buck tracciato a mano, sbroglio automatico)

`hhg-shield.kicad_pcb` è generato da `hardware/shield/scripts/gen_pcb.py` e sbrogliato da
`scripts/route_pcb.py` (stessa regola: niente sovrascrittura senza `--force`). Scheda 150 × 110 mm
a 2 strati, fori M3 negli angoli.

| Zona | Posizione | Contenuto |
|---|---|---|
| Ingresso 24 VAC | in alto a sinistra | J1, F1, F2, TVS, ponte, C bulk |
| Buck 5 V | a sinistra, al centro | TPS54360B, L1, diodo, condensatori; tracciato a mano (vedi sotto) |
| Valvole | in alto a destra | J2 con la TVS di ogni uscita; da sinistra COM, MV, Z4, Z3, Z2, Z1 (morsetto ruotato di 180° per avere gli ingressi dei fili verso il bordo); ACS724 accanto a COM |
| Relè | al centro | da sinistra K5, K4, K3, K2, K1, verticali: contatti NO/NC verso i morsetti, bobina e COM verso i driver |
| Feedback | sotto i driver | optoisolatori con l'ingresso verso l'alto (24 VAC) e l'uscita verso la logica; tra driver e opto un corridoio per VALVE_COM |
| VSYS | sotto il driver di K5 | D4 e C9, all'uscita +5 V del buck |
| Logica | in basso | Pico orizzontale con USB sul bordo sinistro e lato SWD libero, filtri ADC vicini ai pin, RTC e batteria, comparatore, J3 pannello, J4 UART, reset |

- **Classi di net** (nel `.kicad_pro`):
  - `AC24V` (`*AC_*`, `*VALVE_*`, `*/Z?`): pista da 1 mm, isolamento di 0,5 mm;
  - `ACsig` (ingressi degli opto, `*/FB_R?`, `*/FB_LED?`): pista da 0,3 mm, isolamento di 0,5 mm;
  - `Power` (GND, +5V, +3V3, VDC, VSYS, BUCK_SW, AGND): pista da 0,5 mm.
- **Piani GND** su entrambi i lati, nel buck e nella zona logica (sotto y = 64 mm; a sinistra da
  y = 31 mm). Il lato a 24 VAC non ha rame GND, perché non è riferito a GND. Pad SMD collegati
  pieni, pad THT con thermal. Le aree di riempimento dei due lati sono unite da via di
  cucitura su una griglia di 5 mm.
- **Buck** (`BUCK_TRACKS` in `gen_pcb.py`, piste bloccate):
  - stadio di potenza sopra U1, perché SW è il pin 8 in alto a destra; compensazione,
    RT e feedback sotto U1, lontano dal nodo SW;
  - nodo SW corto (U1 → D3 → L1) sul lato superiore, condensatori d'ingresso accanto a VIN;
  - ritorni GND sul lato superiore più via verso il piano inferiore, che sotto il buck è pieno;
  - partitore del feedback collegato a C7 con una pista dedicata (misura Kelvin);
  - il router non entra nell'area del buck: VDC, +5V e GND ne escono solo da stub bloccati.
- **Sbroglio** (`route_pcb.py route <freerouting>`), con Freerouting 2.5.0:
  1. prima le sole net AC, con un divieto sulla zona logica e sul buck, poi bloccate;
  2. poi tutte le altre, con il lato inferiore 3 volte più costoso, per tenere intero il piano GND;
  3. le net passate dentro il buck vengono ritracciate con un divieto sul buck;
  4. infine si allargano le piste ristrette, si correggono gli isolamenti arrotondati sotto la
     regola, si aggiungono le via di cucitura e si collegano pieni i pad con thermal incompleto.
- **Note su Freerouting**:
  - si usa il pacchetto Linux della release ufficiale, che include il proprio runtime: Java
    non serve;
  - va lanciato senza rete (`unshare -rn`), perché altrimenti invia dati di utilizzo a
    `api.freerouting.app`;
  - il piano GND non viene passato nel DSN e GND è tracciata come net normale; i riempimenti si
    aggiungono dopo;
  - Freerouting non vede alcuni collegamenti delle piste bloccate e aggiunge copie: lo script
    toglie quelle delle net AC e ritraccia quelle che entrano nel buck;
  - l'opzione `ignore_net_classes` non ha effetto, quindi per sbrogliare solo alcune net lo
    script toglie dal DSN i pin delle altre. Le net AC però devono restarci, altrimenti
    Freerouting applica ai loro pad l'isolamento di 0,2 mm invece di 0,5 mm;
  - il risultato cambia un po' da un'esecuzione all'altra.
- **Verifica** (2027-01-02, `kicad-cli`): ERC con 0 violazioni; DRC senza errori, 0 connessioni
  mancanti, parità schema/PCB senza differenze, serigrafia senza sovrapposizioni. Resta solo
  l'avviso `lib_footprint_mismatch` sulla Pico (vedi sotto).
- **Risultato:** 288 via. Piste sul lato inferiore 1028 mm. Nessuna pista AC nella zona logica,
  nessuna pista di +5V o VDC aggiunta dal router dentro il buck. Restano 3 tratti di segnale da
  0,187 mm (LED_R e VBAT), 2 da 0,2 mm e 6 tratti AC ristretti a 0,6–0,75 mm. I pad 23 e 28 (GND)
  della Pico hanno il collegamento pieno al piano, perché le piste vicine tagliavano i raggi del thermal.
- **Posizioni sensibili:** il risultato dipende molto da U3–U6, F2 e C2 in `gen_pcb.py`. Con spostamenti
  di 0,5–1 mm il router può lasciare connessioni aperte: controllare sempre la riga `DRC` finale.
- **Serigrafia:** i riferimenti in conflitto sono spostati in automatico attorno al componente.
  I riferimenti dei TVS D6–D14 stanno solo sullo strato Fab, perché sotto il morsetto c'è posto
  solo per le etichette Z1…COM.
- **Footprint della Pico:** l'avviso `lib_footprint_mismatch` compare anche inserendo il
  footprint della libreria di KiCad 9.0.2 senza nessuna modifica, quindi non dipende dal
  generatore. Da ricontrollare con «Update Footprints from Library» o con una versione più
  recente di KiCad.
- **Verificato col render 3D:** ingressi dei fili dei morsetti verso il bordo (prima bozza).

#### Punti aperti dello sbroglio

1. **Revisione a vista in KiCad:** lo sbroglio è automatico; controllare soprattutto il
   percorso di VSYS da D4 alla Pico, le piste analogiche (I_DIV, SUP_SENSE) e il corridoio di
   VALVE_COM.
2. **Regole del fornitore:** piste minime da 0,187 mm e isolamento di 0,2 mm sui segnali, da
   confrontare con le regole del fornitore scelto.
3. **Contenitore e fori di fissaggio:** la scatola scelta (§9.1) accoglie lo shield così com'è
   (150 × 110 mm, fori M3 a 142 × 102 mm) su un pannello interno, quindi piazzamento e sbroglio
   non cambiano.

### 9.1 Contenitore (bozza 3D)

Il modello è generato da `hardware/enclosure/scripts/gen_enclosure.py` (CadQuery, da installare
con `pip install cadquery`). Lo script scrive in `hardware/enclosure/3d/` lo STEP dell'insieme,
uno STEP per parte e tre render con lo shield montato; con `--with-shield-step` scrive anche lo
STEP con lo shield dentro (circa 60 MB). Stampa le distanze di controllo ed esce con errore se
c'è un'interferenza.

| Parte | Componente standard | Note |
|---|---|---|
| Scatola | Gewiss **GW44208** (serie 44 CE), pareti lisce, coperchio basso a vite, RAL 7035 | interno 240 × 190 × 90 mm, esterno 254 × 200 × 98 mm; IP56, IK08, −25…+60 °C |
| Piastra di fondo | Gewiss **GW44616**, lamiera zincata | 230 × 170 × 1,5 mm, sulle torrette della scatola con le viti autofilettanti in dotazione; vi si forano i 4 fori dello shield (142 × 102 mm, Ø3,2) |
| Distanziali | 4 × esagonale M3 × 10 mm F/F | lo shield sta 10 mm sopra la piastra |
| Pulsante Btn (GP18) | ONPOW **GQ16F-10/J/S**, acciaio inox, 1NO momentaneo | foro Ø16 mm, M16×1, ghiera Ø18 mm sporgente 1,5 mm, 17,5 mm dietro il pannello, pannello fino a 6 mm; IP65, IK08 |
| Display | modulo OLED 1,3" **SH1106** 128 × 64 I2C, 4 pin | dietro il coperchio; finestra 32 × 20 mm; 4 viti M2,5 × 10 svasate, distanziali da 3 mm e dadi |
| Vetrino | policarbonato trasparente 50 × 48 × 2 mm | incollato all'esterno: sigilla la finestra e copre le teste delle viti |
| Encoder | Bourns **PEC11R-4220F-S0012** con pulsante | foro Ø7,3 mm, boccola M7×0,75 con dado e rondella in dotazione, albero Ø6 mm; manopola Ø20 mm; **solo IP40** |
| LED RGB | 5 mm tondo, catodo comune, 4 reofori | foro Ø5,2 mm; inserito da dentro fino al collarino (Ø5,8 mm), fissato e sigillato con silicone neutro |
| Pressacavi | M20 (valvole) e M16 (24 VAC) | nella parete inferiore, davanti a J2 e J1; fori da Ø20,5 e Ø16,5 mm da confermare sul datasheet del pressacavo |

- **Costo (prezzi online di gennaio 2027, IVA inclusa dove indicata):** scatola circa 17–24 €,
  piastra circa 5–6,50 €, in totale 22–31 €. La soluzione precedente, Hammond 1554V2GY + 1554VPL,
  costava circa 61–68 $.
- **Rispetto alla Hammond:** IP56 invece di IP66, e resistenza ai raggi UV «limitata» secondo la
  scheda Gewiss. Montare la scatola all'ombra o sotto una tettoia, non in pieno sole.
- **Taglia inferiore scartata:** nella GW44207 (190 × 140 × 70 mm, circa 11–14 €) lo shield entra
  con soli 0,9 mm per lato tra le colonne delle viti, e gli scarichi d'angolo della piastra
  GW44615 cadono sui fori dello shield: servirebbe una piastra su misura.
- **Orientamento:** a parete, con i pressacavi in basso. Lo shield è ruotato di 180°, così i
  morsetti guardano i pressacavi; tra il bordo del PCB e la parete restano 55 mm per i fili.
- **Quote di controllo:** reofori a 8 mm dalla piastra; 51 mm liberi tra il componente più alto
  (la Pico sugli zoccoli) e il coperchio; la parte più sporgente sotto il coperchio, il pulsante,
  resta 36 mm sopra lo shield.
- **Fissaggio a parete:** 4 punti a 194 × 140 mm negli angoli, fuori dalla piastra. Dopo il
  montaggio chiudere i fori con gli accessori Gewiss GW44621/GW44622.
- **Modello:** la scatola esportata è semplificata, con le quote misurate sullo STEP ufficiale
  (`gw44_lc_240-190-90.stp`, dalla pagina prodotto GW44208 di gewiss.com). Quel file non è nel
  repository; con `--box-step` il controllo delle interferenze e i render usano la geometria
  ufficiale. Il controllo così eseguito non trova interferenze.
- **Disposizione sul coperchio:** display, encoder, LED e pulsante in fila, 15 mm sopra il
  centro, a x = −45, +15, +42,5 e +70 mm dal centro.
- **Fori del modulo OLED da misurare prima di forare:** l'interasse 30,4 × 28,5 mm è ipotizzato.
  I moduli da 1,3" cambiano da un produttore all'altro e in `documents/` c'è la scheda del solo
  chip SH1106. Si corregge con `LCD_HOLE_X` e `LCD_HOLE_Y` nello script.
- **Encoder:** 24 scatti e 12 impulsi per giro, cioè 2 fronti per scatto come li conta
  `main/src/drivers/encoder.rs`. La versione S0024 darebbe due passi per scatto.
- **Tenuta:** con l'encoder IP40 il coperchio non è più IP56 in quel punto. Serve un cappuccio in
  gomma per boccola M7 oppure un encoder stagno. Provare anche l'adesione della colla del vetrino
  sulla plastica della scatola.
- **Da verificare sul pezzo:** i fori di fissaggio già presenti nella piastra, che la scheda non
  quota e che non sono nel modello.
- **Da fare:** scheda o cablaggio del pannello (§5.7), con le resistenze del LED; valvola di sfiato anticondensa, utile per una scatola stagna all'esterno.

### 9.2 Componenti: ciclo di vita e montaggio

Verifica del 2027-01-02 su datasheet dei costruttori e distributori. I codici ordinabili sono nel
campo `MPN` dei simboli (tabella `MPN` in `gen_schematic.py`).

| Rif. | Prima | Problema | Adesso |
|---|---|---|---|
| U1 | TPS54360DDA | sconsigliato da TI per i nuovi progetti (SLVAEA1) | **TPS54360BDDAR**, stessi pin e stesso footprint |
| L1 | SRP1245A da 33 µH | non esiste: la serie si ferma a 22 µH | **SRP1265A-330M**, stesse piazzole raccomandate, alta 6,2 mm invece di 4,8 |
| F2 | 1,1 A in 1812 | non esiste a 60 V: in 1812 il massimo è 33 V | **2920L110/60MR**, formato 2920 (alternativa: Yageo SMD2920B110TF/60) |
| F1 | 0,5 A in 1812, generico | molti PTC da 0,5 A in 1812 sono solo da 15–30 V | **MF-MSMF050/60X-2** (60 V), stesso footprint |
| U3–U6 | LTV-814, DIP-4 a foro passante | attivo, ma unici integrati da saldare a mano | **LTV-814S-TA1-A**, SMD, stessi pin |
| U9 | DS3231SN | codice senza `#` fuori produzione | **DS3231SN#**, stesso componente in versione RoHS |
| U7 | ACS724LLCTR-05AB | codice incompleto | **ACS724LLCTR-05AB-T** |
| U8 | LM393 | specificato solo per 0–70 °C, la scatola sta all'esterno | **LM393BIDR**, −40…85 °C, stessi pin |
| C3, C22 | 2,2 µF 100 V in 1206, generico | sotto i 42 V di lavoro la capacità reale rischiava di scendere sotto i 3 µF richiesti | **C3225X7S2A475K200AB** (TDK, 4,7 µF 100 V X7S), formato 1210 |
| D2 | DF04S | nessuno: attivo. DF04S1 e DF04S2 sono invece obsoleti | invariato |

- **Fori passanti rimasti**, tutti voluti: relè, morsetti, connettori, strip della Pico, pulsante e
  C1 (corrente o sforzo meccanico).
- **Footprint di L1:** si usa `L_Bourns_SRP1245A`, perché KiCad non ha quello della SRP1265A e
  le piazzole raccomandate dai due datasheet coincidono (14,2 / 8,0 / 5,0 mm).
- **PTC in temperatura:** F2 tiene 1,1 A a 23 °C e meno in una scatola al sole. Da confrontare con
  la curva di derating e con i circa 0,6 A di una zona più MV.
- **Attivi e invariati**, ora con un codice: B360-13-F (D3), SS14-E3/61T (D4), SMBJ40CA (TVS),
  1N4148W-7-F, BAT54S-7-F, MMBT2222A-7-F, GRM31CR61A476KE15L (C7, C8), EEU-FR1J471 (C1),
  B3F-1000 (SW1), Keystone 3034 (BT1), Phoenix 1715721 (J1) e 1710726 (J2).
- **Relè SRD-05VDC-SL-C:** in vendita presso più distributori, ma Songle non pubblica uno stato del ciclo di vita.
  Il formato è prodotto anche da Sanyou.
- **Capacità effettiva di C3/C22 e C7/C8:** con la tensione continua applicata è più bassa di quella
  nominale. C3 + C22 valgono 9,4 µF nominali: per avere i 3 µF effettivi del datasheet basta che a
  42 V ne resti il 32 %. Da confermare sulla curva TDK (il sito blocca i download automatici). Per
  l'uscita vale il §4.1.
- **Altezza di C1:** 25 mm, 5 mm più del modello 3D del footprint. È il componente più alto della scheda, ma nella
  scatola lo spazio sopra lo shield basta (§9.1).
- **TVS D1:** blocca a 64,5 V al picco nominale, contro i 65 V massimi assoluti di U1. Il margine è sottile, ma
  C1 assorbe gran parte dell'impulso.
- **Senza codice:** resistenze e condensatori comuni, strip, J3 e J4, componenti standard con più costruttori.
- **Tempi di consegna lunghi** se non a magazzino: DS3231SN#, ACS724, B360-13-F.
- **Aggiornare i codici:** modificare `MPN`, poi `gen_schematic.py --force` e `gen_pcb.py --update-fields`,
  che non tocca piazzamento e sbroglio.

## 10. Punti aperti

- Revisione a vista dello sbroglio (elenco in «Punti aperti dello sbroglio», §9).
- Scelta dei componenti reali del buck (C7/C8 con derating verificato) e verifica sul banco della stabilità (§4.1).
- Scelta finale dei componenti: taglia del trasformatore, valori finali delle soglie.
- Progetto della scheda del pannello (connettore 2×6 del §5.7).
- Contenitore (§9.1): scelta dei pressacavi; misura dei fori del modulo OLED; tenuta
  dell'encoder.
- Verifica del bilancio del 5 V con una misura reale della Pico 2 W con WiFi attivo.
