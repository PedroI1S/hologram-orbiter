//! Configurações do firmware POV do rotor (Hologram Orbiter v4.0).
//!
//! Todos os ajustes de bancada (clock SPI, brilho, ordem dos painéis, offset
//! do Hall, tempos das cenas) ficam centralizados aqui.

/// Número de LEDs por fita (painel).
pub const NUM_LEDS: usize = 29;

/// Número de colunas angulares por volta completa (360° / 180 = 2° por coluna).
pub const NUM_COLS: usize = 180;

/// Frequência do clock SPI Quad em MHz.
/// 8 MHz = ~124 µs por quadro (janela a 1800 RPM = 185,2 µs → 61 µs de folga),
/// conservador para o Painel 3 ligado direto em 3,3 V no GPIO7.
/// Se o Painel 3 ficar 100% estável, pode subir para 10–12 MHz; se piscar, baixar para 6 MHz.
pub const SPI_CLOCK_MHZ: u32 = 8;

/// Brilho global APA102/HD107S (1..=31).
/// 12/31 (~39%) dá ótima visibilidade com margem folgada na fonte 5 V (≤ 4,25 A).
/// Em bancada pelo USB, reduzir para 3–4.
pub const GLOBAL_BRIGHTNESS: u8 = 12;

/// Brilho reduzido usado no medidor de bateria no boot e no modo parado.
pub const IDLE_BRIGHTNESS: u8 = 4;

/// Deslocamento angular (em colunas, 0..NUM_COLS) de cada painel [P1, P2, P3].
/// Os três painéis ficam a 120° entre si (60 colunas).
/// Se na cena de calibração (P1=vermelho, P2=verde, P3=azul) P2 e P3 aparecerem
/// invertidos ou borrados, troque para `[0, 120, 60]`.
pub const PANEL_COL_OFFSET: [usize; 3] = [0, 60, 120];

/// Offset angular global em colunas (0..NUM_COLS) para girar a "frente" da imagem
/// em relação à posição do ímã/sensor Hall.
pub const HALL_OFFSET_COLS: usize = 0;

/// Inverte o eixo vertical se a fita estiver montada de cima para baixo.
/// `true`: LED 0 no topo, LED 28 embaixo (ajustado na bancada).
pub const INVERT_VERTICAL: bool = true;

/// Sentido de giro visto de cima: `true` = anti-horário (padrão v4.0).
/// Se o texto aparecer espelhado horizontalmente, inverta este booleano.
pub const ROTATION_CCW: bool = true;

/// Filtro anti-repique do sensor Hall (µs). 2000 µs permite até 30 000 RPM.
pub const HALL_DEBOUNCE_US: u64 = 2_000;

/// Período mínimo válido de uma volta (µs) — 20 ms = 3000 RPM.
pub const MIN_PERIOD_US: u64 = 20_000;

/// Período máximo para ativar o modo POV (µs) — 200 ms = 300 RPM.
/// Abaixo de 300 RPM o rotor fica em modo de espera (sem imagem borrada).
pub const MAX_PERIOD_US: u64 = 200_000;

/// Tempo sem pulso do Hall (µs) para considerar o rotor parado.
#[cfg(not(feature = "simular-giro"))]
pub const HALL_TIMEOUT_US: u64 = 350_000;

/// Período simulado quando compilado com `--features simular-giro` (33 333 µs ≈ 1800 RPM).
#[cfg(feature = "simular-giro")]
pub const SIMULATED_PERIOD_US: u64 = 33_333;

/// Duração de cada cena no carrossel automático (ms).
pub const SCENE_DURATION_MS: u64 = 8_000;

/// Duração da cena inicial de calibração (ms).
pub const CALIBRATION_DURATION_MS: u64 = 5_000;

/// Divisor resistivo de V_BAT (150 kΩ / 47 kΩ) no GPIO0.
pub const DIVISOR_NUM: u32 = 197;
pub const DIVISOR_DEN: u32 = 47;

/// Limiares de tensão da bateria 2S LiFePO4 (mV).
pub const BAT_USB_MV: u32 = 5_000;
pub const BAT_VAZIA_MV: u32 = 6_000;
pub const BAT_CHEIA_MV: u32 = 6_800;

/// Cor RGB (0..=255 por canal).
pub type Rgb = (u8, u8, u8);
pub const BLACK: Rgb = (0, 0, 0);
