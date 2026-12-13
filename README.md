# Hologram Orbiter

Display volumétrico por **persistência de visão (POV)**. Três painéis de LEDs
giram a **1800 RPM** em torno de um eixo vertical e desenham, a cada volta, uma
imagem cilíndrica de **Ø208 × 201 mm** (29 LEDs × 180 colunas, 90 Hz de imagem)
que parece flutuar no ar. A imagem pode ser trocada pelo celular, por uma página
servida pela própria base.

Projeto da disciplina **Oficina de Integração** (8º semestre). Esta branch
(`main`) contém a **versão de entrega v4.0**: mecânica, eletrônica e firmware.

![Montagem do rotor e da base](proposta/figs/cad_montagem.png)

---

## Como funciona

```
          celular (Wi-Fi)                      rotor (gira a 1800 RPM)
               │                       ┌──────────────────────────────────┐
               ▼                       │ ESP32-C3 ── SPI Quad ──► 3 painéis│
   ┌───────────────────────┐ ESP-NOW   │   ▲   ▲                  HD107S   │
   │ ESP32 da base         │ ────────► │   │   └ Hall A3144 (índice/volta) │
   │  · portal web (AP)    │           │   └ bateria 2S LiFe + buck 5 V    │
   │  · sinal do ESC 50 Hz │           └──────────────────────────────────┘
   └───────────┬───────────┘                         ▲
               ▼                                     │ eixo
        ESC BLHeli_S ────────► motor AX-2810Q 750KV ─┘
                                      │
                    torre maciça sobre palco suspenso em paralelogramo
```

- **Mecânica:** aranha de três braços em PETG com os painéis de LED em ABS,
  montada no motor **AX-2810Q 750KV**. O motor fica numa torre maciça sobre um
  palco **suspenso em paralelogramo** (8 hastes flexíveis), que isola a mesa da
  vibração e pode ser travado para operar rígido.
- **Rotor:** um **ESP32-C3** gira junto com os painéis. A cada volta o sensor
  **Hall** marca o início; o período medido divide a volta em 180 colunas, e
  cada coluna sai para os três painéis ao mesmo tempo pela interface **SPI Quad**
  (CLK comum + um DATA por painel, nível ajustado por um `74AHCT125`).
- **Base:** uma **ESP32** gera o sinal do ESC (rampa, teto, parada, watchdogs) e
  mantém o ponto de acesso Wi-Fi com a página de controle; o que o usuário envia
  segue por **ESP-NOW** até o rotor.

## Números de projeto

| Grandeza | Valor |
|---|---|
| Rotação | **1800 RPM** (30 voltas/s, 90 Hz de imagem com 3 painéis) |
| Cilindro de imagem | **Ø208 × 201 mm**, 29 LEDs × 180 colunas |
| LEDs | 3 fitas **HD107S** (protocolo APA102), 29 LEDs por painel |
| Motor / ESC | **AX-2810Q 750KV** / ESC **BLHeli_S 20 A** |
| Fonte do motor | 10–12 V, limite de 30 A |
| Bateria do rotor | 2S **LiFePO₄** (6,0–7,2 V) + regulador buck 5 V |
| Corrente prevista em regime | ~4 A de fase, ~15 W na fonte |
| Massa do rotor | teto de projeto 420 g |
| Modos da suspensão | translação 4,4 Hz (~263 RPM), giro 12,7 Hz (~759 RPM), torre ~89 Hz |

A memória de cálculo completa está em
[`01-ESPECIFICACAO-CAD-v4.0.md`](01-ESPECIFICACAO-CAD-v4.0.md) e nos relatórios
gerados pelo CAD ([`Hologram_Orbiter_v4/reports/`](Hologram_Orbiter_v4/reports/)).

## Estrutura do repositório

| Pasta / arquivo | Conteúdo |
|---|---|
| [`01`–`07-*.md`](#documentação) | Especificação, plano, componentes, ensaios, esquema elétrico, pendências e glossário |
| [`Hologram_Orbiter_v4/`](Hologram_Orbiter_v4/README.md) | CAD paramétrico (Blender + Python), STLs, DXF, guias de impressão e montagem, relatórios de aceitação |
| [`eletronica/interface/`](eletronica/interface/README.md) | Interface SPI Quad: circuito, roteiro de montagem manual e PCB KiCad de referência (não fabricada) |
| [`firmware/`](firmware/README.md) | Firmwares em Rust (`no_std`, `esp-hal`) da base e do rotor, e configuração do ESC |
| [`proposta/`](proposta/README.md) | Proposta inicial, figuras e apresentações |

### Firmware

| Pasta | Placa | Função |
|---|---|---|
| [`firmware/esp32-base/`](firmware/esp32-base/) | ESP32 (base) | **v0.4.0**: sinal do ESC no núcleo 1; portal Wi-Fi + ESP-NOW no núcleo 0 |
| [`firmware/controle-motor/`](firmware/controle-motor/) | — | Lógica do sinal do ESC (rampa, teto, parada), testada no computador |
| [`firmware/rotor-pov/`](firmware/rotor-pov/) | ESP32-C3 (rotor) | Desenho POV: SPI Quad com DMA, Hall, bateria, cenas |
| [`firmware/protocolo-pov/`](firmware/protocolo-pov/) | — | Protocolo ESP-NOW comum (imagem 180 × 29 em RGB565, CRC32) |
| [`firmware/esc/`](firmware/esc/registro.md) | ESC | Configuração BLHeli_S gravada e script para regravar |

## Como usar

### 1. Peças impressas

Os STLs prontos estão em
[`Hologram_Orbiter_v4/exports/stl/`](Hologram_Orbiter_v4/exports/stl/). Estrutura
em **PETG**, painéis em **ABS**; materiais, orientação e ordem de impressão em
[`Hologram_Orbiter_v4/README.md`](Hologram_Orbiter_v4/README.md). Para regenerar
o CAD (Blender 5.x + Python 3 com NumPy):

```sh
cd Hologram_Orbiter_v4
./scripts/build.sh
python3 -m unittest discover -s tests -v
```

### 2. Firmware

Requer o toolchain Rust para ESP (`espup`) e `espflash`; instalação em
[`firmware/README.md`](firmware/README.md).

```sh
# ESP32 da base (ESC + portal)
cd firmware/esp32-base && cargo run --release

# ESP32-C3 do rotor (POV)
cd firmware/rotor-pov && cargo run --release
```

### 3. Operação

1. Prender a base pelas quatro abas e conferir a contenção ao redor do rotor.
2. Ligar a bateria do rotor (chave tangencial) e a fonte do motor.
3. Conectar o celular à rede Wi-Fi **`HologramOrbiter`** e abrir
   `http://192.168.4.1`. A senha da página está em `WEB_PASS`
   ([`firmware/esp32-base/src/portal.rs`](firmware/esp32-base/src/portal.rs)).
4. Dar a partida pela página ou pelo botão D32; parar pela página ou pelo
   botão D33.

## Segurança

O rotor guarda **~27 J** a 1800 RPM e um painel solto sai a ~19 m/s.
Operar sempre com a **contenção** montada, a base grampeada, à distância e com
**grampo ou resistor de descarga** no barramento do ESC (a frenagem devolve
energia à fonte). Sentido de giro: **anti-horário visto de cima**.

## Documentação

| Uso | Arquivo |
|---|---|
| Cotas, geometria e memória de cálculo | [`01-ESPECIFICACAO-CAD-v4.0.md`](01-ESPECIFICACAO-CAD-v4.0.md) |
| Fases e portões `G0`–`G5` | [`02-PLANO-DE-PROJETO-v4.0.md`](02-PLANO-DE-PROJETO-v4.0.md) |
| Componentes, ferragens e instrumentos | [`03-LISTA-DE-COMPONENTES-v4.0.md`](03-LISTA-DE-COMPONENTES-v4.0.md) |
| Critérios de aceite físico (`C0`, `A`–`E`) | [`04-PLANO-DE-ENSAIOS-v4.0.md`](04-PLANO-DE-ENSAIOS-v4.0.md) |
| Eletrônica SPI Quad, ESC e firmware | [`05-ESQUEMA-ELETRICO-v4.0.md`](05-ESQUEMA-ELETRICO-v4.0.md) |
| Pendências | [`06-PENDENCIAS-ABERTAS-v4.0.md`](06-PENDENCIAS-ABERTAS-v4.0.md) |
| Medições, vocabulário e premissas | [`07-GLOSSARIO-E-PREMISSAS.md`](07-GLOSSARIO-E-PREMISSAS.md) |

Os parâmetros do CAD governam as cotas, a especificação governa os requisitos e
o plano de ensaios governa o aceite físico.

## Limitações conhecidas

- **Validado até `1250 µs` (~660 RPM, 33 FPS)** por 5–10 min com a base sem
  óleo, a 10,4 V. É o maior pulso testado, não o limite: os 1800 RPM não foram
  ensaiados por falta de tempo e pelo histórico de quebras. O teto do firmware
  está em `1300 µs` até calibrar pulso × RPM; o modelo previa ~970 RPM nesse
  pulso, o que sugere arrasto maior que o estimado (hipótese a confirmar, ver
  [`06-PENDENCIAS-ABERTAS-v4.0.md`](06-PENDENCIAS-ABERTAS-v4.0.md)).
- A rotação só é ajustada pelo terminal serial. O botão da base parte em
  `1200 µs`, que não sustenta o giro (o motor para por volta de `1160 µs`):
  foi essa a causa da parada após ~3 min em 05/12. Com `1250 µs` o giro se
  mantém.
- A partida com chute (perfil *overshoot*) quebrou um braço da aranha na v3.0
  e não é usada: a partida é manual, pelo terminal. O perfil continua no
  firmware, sem validação na v4.0.
- Para a próxima revisão do CAD: canaleta ou ganchos para a fiação das fitas,
  alojamento para as porcas da chapa do motor, furo da aranha, chapa `R01` e
  suporte do ímã dimensionados para o motor escolhido.
- A interface do protótipo é uma placa de cobre corroída em ácido, projetada pela equipe no Fusion (não publicada no repositório). A PCB KiCad de
  [`eletronica/interface/`](eletronica/interface/README.md) não foi fabricada.
- O medidor de bateria do rotor depende de bom contato na solda do `GPIO0`: um
  mau contato chegou a fixar a leitura em ~2,9 V no pino.
- O ensaio de vibração `C0` da torre não foi concluído (o módulo MPU6050
  disponível estava com defeito).

## Histórico e arquivos legados

A branch [`legacy`](https://github.com/PedroI1S/hologram-orbiter/tree/legacy)
guarda o repositório completo como estava antes desta limpeza: versões
anteriores do projeto (v2.1 e v3.0, base rígida com motor A2212), revisões
técnicas, registros de gravação do ESC, arquivos de impressão de teste e os
firmwares de ensaio de bancada do C3 (sequência das fitas, medidor de bateria,
teste do Hall com registro na flash e sondas de sinal).
