# Pendências abertas — Hologram Orbiter v4.0

Lista unificada do que **falta medir, decidir ou validar em bancada** para o
**Hologram Orbiter v4.0** (atualizada em 07/12/2026; promovida em 14/11/2026 com a base em
paralelogramo + aranha reforçada + motor `AX-2810Q 750KV` + `SPI Quad`).
Pendências exclusivas da v3.0/A2212 permanecem arquivadas em
[`legado/v3.0/`](https://github.com/PedroI1S/hologram-orbiter/tree/legacy/legado/v3.0/).

---

## Estado da entrega (07/12/2026)

**Validado:** conjunto completo (base suspensa **sem óleo** na bandeja, aranha,
três painéis, eletrônica de bordo em placa de cobre feita pela equipe e firmware `esp32-base`
v0.4 + `rotor-pov`) girando a **`1250 µs` → 33 FPS ≈ `660 RPM`** (FPS = RPM ÷ 20)
por **5–10 min**, sem dano, com a fonte em **10,4 V**. A `660 RPM` cai dentro da banda prevista do modo de
giro do palco (`645–873 RPM`, `12,66 Hz`) e não houve vibração preocupante.

**Não validado:** rotação acima de `1250 µs` e os `1800 RPM` de projeto. Não
foram tentados, por falta de tempo e pelo histórico de quebras; a avaliação da
equipe é que o teto real do conjunto é bem superior. O
`CEILING_US` do [`firmware/controle-motor`](firmware/controle-motor/src/config.rs)
foi reduzido de `1831 µs` (teto de teste sem aranha, ~4000 RPM pelo modelo)
para **`1300 µs`** até medir pulso, tensão e RPM em mais pontos.

O modelo médio de `CAD/physics.py` previa ~`967 RPM` a `1250 µs` e 10,4 V; o
medido foi ~`660 RPM`. Ou o arrasto real é maior que o estimado, ou a resposta
do ESC em baixa aceleração não é linear; a tabela de pulsos derivada do modelo
não vale sem recalibração.

**Partida:** o perfil com chute (*overshoot*) quebrou um braço da aranha em
27/10 e a frenagem em seguida aumentou muito a oscilação. Desde então a
partida é manual, pelo terminal; o chute continua no firmware, sem uso e sem
validação na v4.0. A parada após ~3 min de 05/12 foi explicada: a `1200 µs` o
giro não se sustenta (o motor para por volta de `1160 µs`); com `1250 µs` ele
se mantém.

### Problemas encontrados para a próxima revisão

| # | Problema | Onde | Encaminhamento |
|---|---|---|---|
| P1 | Falta **canaleta para a fiação das fitas de LED** ao longo dos braços/painéis; os fios ficam soltos. | `01_aranha`, `02_painel_LED` | Canal fechado na alma do braço ou ganchos como os da torre (`Z = 82..113 mm`). |
| P2 | Os **parafusos da chapa do motor** não têm onde encaixar a porca: ela gira junto no aperto. | `05_palco_torre` / `R01` | Alojamento sextavado (trava de porca) sob cada furo `M3/M4` da chapa. |
| P3 | O **furo do motor na aranha** (cubo `Ø6` + base serrilhada `Ø13`) e a **chapa `R01`** (cruz `16/19`, alívio `Ø11`) só servem ao `AX-2810Q`. | `01_aranha`, `R01` | Ajustar `CAD/parameters.json` ao motor que for usado e regenerar. |
| P4 | O **suporte do ímã/Hall na torre** abraça a campânula `Ø35` com só `2,1 mm` de folga (`r_int = 19,6 mm`): um motor com campânula maior que ~`Ø37` bate nele. | `06_suporte_ima` | Afastar o arco do motor escolhido; ver o torque mínimo abaixo antes de trocar de motor. |
| P5 | O **controle de rotação só existe no terminal serial**; o botão da ESP32 só parte ou para no alvo inicial de `1200 µs`, que **não sustenta o giro** do rotor completo (o motor para por volta de `1160 µs`). | `firmware/controle-motor`, `esp32-base` | Subir `INITIAL_TARGET_US` para ~`1250 µs` e levar o ajuste de alvo ao portal web. |
| P6 | A **PCB da interface** em [`eletronica/interface/`](eletronica/interface/README.md) **não foi fabricada**: o protótipo usa uma placa de cobre corroída em ácido, projetada pela equipe no Fusion (não publicada no repositório), adotada na transição para a v4.0. | `eletronica/interface/` | Publicar o projeto da placa usada e decidir entre ela e a PCB KiCad. |

### Torque mínimo do motor (para trocar o `AX-2810Q`)

- **Aceleração:** com a inércia de projeto do rotor (`1,55 g·m²`, não medida),
  chegar a 1800 RPM em 10 s pede `≈ 0,03 N·m`; em 5 s, `≈ 0,06 N·m`.
- **Regime (hipótese):** o modelo de projeto usa `0,051 N·m` de arrasto a 1800 RPM.
  Invertendo o modelo médio do ESC no ponto medido (`1250 µs`, `660 RPM`,
  10,4 V), o arrasto seria ~`0,038 N·m` a 660 RPM; proporcional a `ω²`, isso dá
  **`≈ 0,28 N·m` a 1800 RPM** (~5,5× o previsto, ~`22 A` de fase no `AX-2810Q`,
  acima do teto de `8 A`). Parte da diferença pode ser a resposta não linear do
  ESC, e não arrasto.
- **Para confirmar:** anotar a corrente da fonte com o rotor a `1250 µs`. O modelo
  de projeto prevê ~`0,2 A` a 10,4 V; o arrasto alto daria ~`0,5 A`. Só escolher
  outro motor (≥ `0,3 N·m` se o arrasto alto se confirmar) depois dessa leitura
  e de subir a rotação em degraus acima de `1250 µs`.

---

## Abertas — críticas antes de imprimir/girar

### M1 · Altura exata do corpo do `AX-2810Q 750KV` e folga de rolamentos
Pedro mediu em 13/11/2026 **`29 mm`** da base do motor ao topo da base
serrilhada (`eixo liso Ø4 × 5`, `rosca M4 × 10`, `fios Ø3,0 mm`, `cruz 16/19`,
`R ≈ 0,20–0,25 Ω/fase`), mas a altura isolada do corpo até a campânula
(`26 mm`) ainda vem de catálogo HobbyKing.
- **Fechar assim:** antes de imprimir o palco/torre (`05_palco_torre_PETG.stl`),
  confirmar no paquímetro a altura do corpo até a face da campânula e inspecionar
  manualmente a folga axial/radial dos rolamentos do eixo.

### M2 · Impressão e ensaio de impacto da suspensão (`C0`)
Nenhuma peça da arquitetura v4.0 foi impressa na versão final ainda (`base fixa`,
`palco + torre`, `8 hastes`, `aranha reforçada PETG`, `trava 4 + 4`, `bandeja`).
- **Fechar assim:** imprimir as peças em PETG, montar sobre calços de 4 mm,
  apertar os blocos superiores por último, executar o **ensaio C0** (`04-PLANO-DE-ENSAIOS-v4.0.md`):
  confirmar translação em `4,0–5,0 Hz`, giro em `12–15 Hz` (`Q ≤ 35`) e modo
  combinado **`≥ 95–100 Hz`** (se ficar entre `80` e `95 Hz`, limitar operação
  a `1600 RPM`). Verificar também necessidade de óleo silicone `10 000 cSt` na
  bandeja e reaperto da trava `4 + 4` após 24 h.

### M3 · Sentido de giro, tacômetro e revisão do perfil de partida (`firmware/controle-motor`)
Em 13/11/2026 o `AX-2810Q` girou sem carga após refazer uma solda de fase, com
`ESC BLHeli_S 16.7` gravado (`Startup = 0,50`, `Demag = High`, `Brake on stop = On`).
- **Fechar assim:**
  1. Confirmar com o motor preso (sem aranha) que gira **anti-horário visto de +Z**;
     se inverter, trocar dois fios de fase ou regravar `offset 11 = 2`.
  2. Instalar **grampo ou resistor de descarga (`12,6–16,8 V`) no barramento do ESC**
     (indispensável com `Brake on stop = On`).
  3. Atualizar [`firmware/controle-motor/`](firmware/controle-motor/) para
     atravessar `200–400 RPM` a `≥ 300 RPM/s` (`≥ 50 µs/s`), manter alvo `≥ 1200 µs`
     (fora de `760–870 RPM`), adequar o chute aos limites do Bloqueador D (`≤ 36,1 W`,
     `≤ 1800 RPM`) e calibrar `CEILING_US` com tacômetro no `AX-2810Q`.
  4. Cortar a **chapa `R01` em alumínio 2 mm (furo central Ø11)** antes dos ensaios
     de rotação com rotor completo (a réplica PLA `teste_impresso/` é apenas
     provisória para bancada em baixa rotação).

---

## Abertas — estrutura, massa e instrumentação

### R01 · Resistência, carga FDM e fluência dos painéis (bloqueia lote definitivo)
Seção conferida (`Iyy = 589,885 mm⁴`), estimativa uniforme `3,83–7,83 mm` /
`21,7–29,1 MPa` (`44,5–45 g`). Imprimir os cupons `C01` e `C02` primeiro e
validar transferência de carga, módulo real em ABS/PETG FDM e crescimento de
ponta (`< 0,5 mm` em 1 h no Bloqueador B) antes de liberar operação contínua.
A espiga `11 × 6 mm` (`9,7 MPa` estimados a 10° na aranha reforçada) também não
foi ensaiada com fadiga de partidas/paradas em PETG.

### R04/R05 · Instrumentação de temperatura, fase e 2 planos
- Medição térmica sem contato validada ou sensor embarcado na campânula do
  `AX-2810Q` (nunca termopar com fio girando) e medição embarcada da bateria em G4.
- Referência fixa **1 pulso/volta** sincronizada com duas respostas de
  acelerometria independentes para o balanceamento dinâmico em dois planos (C1).

### D1 / D3 · Pesagem real, SPI Quad na baia e teto de massa (`420 g`)
- Pesar as peças reais impressas em PETG/ABS (infill), placa de interface de cobre
  (`≤ 5,5 g`), ESP32-C3, buck, capacitor, 3 fitas e os **chicotes 4 vias SPI Quad**
  idênticos nos 3 painéis (`+5V`, `GND`, `CLK`, `DATA`).
- Atualizar `CAD/parameters.json` com as massas reais, regenerar contrapesos e
  verificar o envelope disponível para eventual placa própria futura na prateleira
  `Z = 28 mm`.

---

## Abertas — eletrônica de bordo e firmware óptico

### C2 / C3 / C8 · Polaridade, campo do motor e entreferro do A3144
Testar em bancada antes de colar o Hall nu (VCC **5 V**, pull-up `10 kΩ` → **3,3 V**):
- confirmar qual face do ímã leva a saída a **nível baixo** diante da face
  marcada do TO-92 a ~3 mm (C2);
- verificar se o campo estático da campânula `Ø35` do `AX-2810Q` interfere no
  sensor a `r = 29 mm` (C3);
- medir entreferro montado antes de colar o ímã (nominal `2,5 mm`, tolera até
  `3,0 mm` com N35; se passar, calçar ou usar `Ø5 × 3 N52`) (C8).

### C7 · Buck `mini560` — tensão mínima de entrada (`V_in_min ≤ 5,5 V`)
Confirmar no módulo real em carga (`≤ 4,25 A` provisórios) entre `7,2 V` e
`5,8 V` (LiFe 2S) se não entra em dropout abaixo de `4,5 V` na saída, garantindo
`V_IH` do `74AHCT125`/fitas e limite térmico dentro da baia fechada.

### C10 / C11 · Firmware final SPI Quad + enlace ESP-NOW + página web
- Migrar o teste de bancada (`firmware/teste-fitas-c3/`, atualmente em bit-bang
  lento ~250 kHz) para driver **SPI DMA em velocidade nominal** compatível com
  180 colunas a 1800 RPM + interrupção de índice no `GPIO3` + medição de sinal
  no osciloscópio através dos `33 Ω` e chicotes reais (C10).
- Implementar e testar o enlace **ESP-NOW** e portal cativo na `ESP32` da base
  (`tremor < 46 µs`, 100 quadros com CRC na contenção de policarbonato) (C11).

---

## Resolvidas na promoção para v4.0 (histórico recente)

- **R02 (ruptura da aranha v3.0):** tratada estruturalmente na aranha v4.0
  (aleta em D + alma em asa + PETG), na base em paralelogramo e no abandono da
  partida com chute, que causou a ruptura (partida manual desde então).
- **C10 (decisão cadeia vs. SPI Quad):** **SPI Quad adotado** como arquitetura
  principal na placa de interface de cobre e em [`firmware/teste-fitas-c3/`](https://github.com/PedroI1S/hologram-orbiter/tree/legacy/firmware/teste-fitas-c3/).
- **B'1 / C9 (eixo, alívio chapa e ajuste ESC):** eixo/base serrilhada do
  `AX-2810Q` medidos (`29 mm`, `M4`), chapa `R01` ampliada para **Ø11 mm**
  (com réplica PLA provisória em `teste_impresso/`), `R_ef` medida (`0,225 Ω`
  médio) e ESC gravado em 13/11/2026 (`Startup = 0,50`, `Demag = High`,
  `Brake on stop = On`).
- **Baia pequena para fiação:** ampliada para **Ø80/84 × 47 mm** em 13/11/2026.
