# Interface de emergência sem 74AHCT125 (diodo no +V das fitas)

> **Contexto (04/12/2026):** os 6 `74AHCT125` comprados queimaram e não há
> reposição a tempo. Esta montagem **substitui** o buffer U1 da
> [montagem ponto a ponto](MONTAGEM-PONTO-A-PONTO.md) para a entrega. Hall,
> divisor da bateria e potência em estrela continuam como no guia original.
> A versão com buffer segue como referência para depois da entrega.

## 1. Princípio

A HD107S (família APA102) reconhece nível alto a partir de cerca de 70% da
tensão de alimentação dela.

| Alimentação da fita | Nível alto exigido (≈ 0,7 × VDD) | 3,3 V do ESP32-C3 |
|---|---|---|
| 5,0 V (projeto original) | ≈ 3,5 V | **fora** → exigia o buffer |
| ≈ 4,2 V (5 V − 1 diodo) | ≈ 2,9–3,0 V | **dentro**, com ~0,3 V de folga |

Com **um diodo de silício em série no +V de cada painel**, a fita passa a
ler os 3,3 V do ESP32-C3 diretamente. O ESP32-C3, o Hall e o restante
continuam nos 5 V do buck; **só as fitas** ficam em ~4,2 V.

O limiar de 0,7 × VDD é o padrão da família APA102: **não há datasheet da
HD107S no repositório**, por isso a tensão das fitas precisa ser medida na
etapa 3 (§6).

Também foram considerados:

- **Fita no pino 3V3 do C3 Super Mini:** **só para bancada**. O regulador da
  placa não aguenta a corrente dos três painéis, o ESP reinicia e as cores
  azul e verde quase não acendem.
- **Sinal direto com a fita em 5 V:** fora da especificação e intermitente.

## 2. Lista de componentes

### 2.1 Novos (substituem U1, C1, C2, R1, R2, R8, R9)

| Ref. | Qtd. | Componente | Aceita como substituto | Função |
|---|:---:|---|---|---|
| **D1, D2, D3** | 3 | Diodo **1N4007** (ou 1N4001…1N4007) | **1N5819** se for o que houver; ver §2.3 | Queda de ~0,7–0,9 V no +V de cada painel |
| — | ~10 cm | Termorretrátil Ø2–3 mm | fita Kapton | Isolar cada diodo no chicote |

**Não usar 1N4148** no +V: aguenta só ~200–300 mA contínuos.

### 2.2 Mantidos do guia original

| Ref. | Qtd. | Componente | Função |
|---|:---:|---|---|
| R6, R10, R11 | 3 | 33 Ω | Série no CLK de cada painel, a partir do GPIO10 |
| R3 | 1 | 10 kΩ | Pull-up do Hall em **3V3** |
| R4 / R5 | 1 / 1 | 150 kΩ / 47 kΩ | Divisor da bateria → GPIO0 |
| C3 | 1 | 100 nF | Filtro do ADC |
| A3144 | 1 | Sensor Hall | Índice (GPIO3) |
| — | — | Placa perfurada, fio AWG 24 (potência) e AWG 28/30 (sinal) | Igual ao guia original |

Ficam **fora**: U1 (74AHCT125), C1, C2 (desacoplamento do U1) e os
pull-downs R1, R2, R8, R9. Os pull-downs são opcionais: a 5 V eles
puxavam a entrada do U1, que não existe mais.

### 2.3 Escolha do diodo

| Diodo | Queda a ~0,3 A | Tensão na fita | Comentário |
|---|---|---|---|
| **1N4007** (silício) | ~0,8 V | **~4,2 V** | **Preferido** |
| 1N5819 (Schottky) | ~0,35 V | ~4,65 V | Nível alto exigido ≈ 3,25 V: **sem folga**. Usar só se não houver silício; se usar, **dois em série** (~4,3 V) |
| 2 × 1N4007 em série | ~1,6 V | ~3,4 V | Abaixo do provável mínimo de alimentação da fita e com azul fraco: **não usar** |

## 3. Esquema

```
              ┌──────────────────── ESTRELA DO BUCK 5 V ───────────────────┐
              │                                                            │
   ESP32-C3 5V, A3144 VCC              D1 ─►|─ +V Painel 1   (anodo no buck,
                                       D2 ─►|─ +V Painel 2    faixa/catodo
                                       D3 ─►|─ +V Painel 3    na fita)
   GND do ESP, Hall, divisor e painéis: estrela GND (comum a todos)

ESP32-C3 (3,3 V)
  GPIO10 (CLK) ──┬──[R6  33 Ω]──► Painel 1 CLK
                 ├──[R10 33 Ω]──► Painel 2 CLK
                 └──[R11 33 Ω]──► Painel 3 CLK
  GPIO6 ──────────────────────────► Painel 1 DATA
  GPIO5 ──────────────────────────► Painel 2 DATA
  GPIO7 ──────────────────────────► Painel 3 DATA
  GPIO3 ◄──[R3 10k → 3V3]──────── A3144 OUT
  GPIO0 ◄── divisor 150k/47k + 100 nF ◄── VBAT_SW
```

Os pinos são os mesmos do firmware [`teste-fitas-c3`](../../firmware/teste-fitas-c3/)
(CLK = GPIO10, P1 = GPIO6, P2 = GPIO5, P3 = GPIO7). **O firmware não muda.**

## 4. Montagem na placa perfurada

### 4.1 Onde ficam os diodos
- **Opção A (recomendada):** cada diodo **no chicote +V do seu painel**, perto
  da estrela, coberto com termorretrátil. A corrente dos LEDs continua fora da
  placa perfurada, como manda o guia original.
- **Opção B:** se precisar deles na placa, use trilha de **fio AWG 24** do
  terminal de entrada +5 V até cada anodo e de cada catodo até o fio do painel.
  Nunca passe essa corrente por ilha ou trilha fina.
- **Balanceamento:** os três diodos são iguais e ficam no **mesmo raio e na
  mesma posição relativa** de cada braço. Um 1N4007 tem ~0,35 g, cerca de
  10 g·mm a 30 mm, mais que os 8,4 g·mm admissíveis. Fora de simetria, ele
  desbalanceia o rotor sozinho.

### 4.2 Passo a passo
1. **Identifique a faixa** de cada diodo e marque o lado do catodo no fio que
   vai para a fita.
2. Solde D1, D2 e D3 em série no +V de cada painel: **anodo do lado do buck,
   faixa do lado da fita**. Isole com termorretrátil.
3. Na placa perfurada, monte o **nó CLK**: fio do GPIO10 → três resistores de
   33 Ω em leque → P1_CLK, P2_CLK, P3_CLK.
4. Os fios GPIO6, GPIO5 e GPIO7 vão **direto** a P1_DATA, P2_DATA e P3_DATA:
   use emenda na placa ou ligação direta no chicote.
5. Monte o Hall (R3 em **3V3**) e o divisor (R4, R5, C3) **exatamente** como nos
   passos 6 e 7 do [guia original](MONTAGEM-PONTO-A-PONTO.md).
6. Ligue os GNDs: ESP32-C3, Hall, divisor e os três painéis na **estrela GND**.
   **GND comum é obrigatório:** sem ele o sinal não tem referência e o ESP pode
   queimar. Essa é uma das suspeitas para a queima dos 74AHCT125.

## 5. Testes a frio (sem energia)

| # | Ponto | Esperado | OK |
|:---:|---|---|:---:|
| 1 | Diodo de cada painel, multímetro em modo diodo: vermelho no lado do buck, preto no lado da fita | 0,5–0,7 V (1N4007) | [ ] |
| 2 | Mesmo diodo, pontas invertidas | aberto (OL) | [ ] |
| 3 | GPIO10 → P1_CLK, P2_CLK, P3_CLK | ≈ 33 Ω cada | [ ] |
| 4 | GPIO6/5/7 → P1/P2/P3_DATA | ≈ 0 Ω, sem cruzamento entre painéis | [ ] |
| 5 | +5 V da estrela ↔ GND | sem curto | [ ] |
| 6 | +V de cada painel (após o diodo) ↔ GND | sem curto | [ ] |
| 7 | GND do ESP ↔ GND de cada painel | ≈ 0 Ω | [ ] |
| 8 | Nó HALL ↔ 3V3 do ESP | ≈ 10 kΩ | [ ] |

## 6. Energização

1. **Buck sozinho**, fonte a 7 V com limite de 300 mA, sem ESP e sem fitas:
   meça 5,0 V na estrela.
2. **ESP pelo USB, fitas desligadas:** grave o `teste-fitas-c3` com
   `--features apagado`.
3. **Um painel** ligado com o ESP rodando `apagado`:
   - Meça o +V do painel **depois do diodo**: tem que dar **4,0 a 4,4 V**.
   - Abaixo de 3,9 V: diodo errado ou dois em série.
   - Acima de 4,5 V: provavelmente Schottky; a margem do sinal some.
4. Grave o firmware normal, primeiro com `--features lento` (~10 kHz) e depois
   o normal. Confira a sequência de identificação (P1 vermelho, P2 verde,
   P3 azul) e a contagem até o LED 29.
5. Ligue os três painéis e repita. Com tudo funcionando, toque nos diodos
   depois de 1 minuto: podem ficar mornos, não quentes.
6. Só então gire o rotor, seguindo o plano de ensaios.

## 7. Limites desta montagem

- **Corrente por painel ≤ 0,5 A** (diodo de 1 A com folga térmica dentro do
  rotor):
  - O firmware usa brilho global **4/31**, branco pleno ≈ 0,25 A por painel:
    pode ficar.
  - **Não passe de 8/31 com branco pleno.**
  - No POV, como cada coluna acende poucos LEDs, a média é bem menor.
- **Brilho:** ~15% menor que a 5 V e cor levemente mais quente. Esperado e
  aceito para a entrega.
- **Margem de sinal:** ~0,3 V. Mantenha os fios de CLK/DATA curtos e junto do
  GND do mesmo painel. Se aparecer pixel piscando ou cor errada só com o rotor
  girando, use `--features lento` ou reduza o clock no firmware.
- **Diodo invertido:** o painel não acende, mas nada queima. A ligação é segura
  nesse sentido.
