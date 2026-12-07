//! Valores de bancada e padrões ao ligar. Teto e pulsos exigem regravação;
//! perfil, alvo e tempos podem ser ajustados pela serial.
//!
//! Faixa PPM: `esc_blheli_s_2026-10-16/parametros-gravados.json`.
//! Armação, partida com chute e teto: esquema 05 §8.2. Fonte do ESC a
//! 10–12 V (ensaio de partida de 19/10/2026, `esc_blheli_s_2026-10-19/`).

use crate::controller::{Limits, MAX_KICK_MS, MAX_RAMP_MS};

/// Sinal servo de 50 Hz (05 §8).
pub const PWM_FREQ_HZ: u32 = 50;
/// Resolução do LEDC: a 50 Hz, 16 bits dão passos de 0,305 µs.
pub const PWM_BITS: u32 = 16;

/// Pulso de armação e de parada. O BLHeli_S só arma vendo acelerador zero,
/// e qualquer pulso abaixo de [`PPM_MIN_US`] é zero.
pub const STOP_US: u16 = 1000;
/// PPM Min Throttle gravado no ESC em 16/10/2026. A subida parte daqui, e não
/// de 1000 µs, para todo o tempo de subida ser de acelerador.
pub const PPM_MIN_US: u16 = 1148;
/// PPM Max Throttle gravado. Com "Programming by TX" ligado, o ESC que vê
/// acelerador máximo ao energizar entra em programação: o chute fica abaixo.
pub const PPM_MAX_US: u16 = 1832;

/// Menor alvo selecionável pelo console, acima do acelerador zero do ESC.
pub const TARGET_MIN_US: u16 = 1150;

/// TETO de regime (05 §8.2): o maior alvo aceito.
///
/// O valor final é o pulso que dá 1800 RPM com o rotor completo, medido com
/// o tacômetro na tensão de fonte em uso; sem governor, o mesmo pulso gira
/// mais rápido com mais tensão. Em 30/10/2026 o teto de teste sem aranha
/// foi a 1831 µs (~4000 RPM pelo modelo, quase 5× a carga centrífuga de
/// projeto). Em 07/12/2026 voltou a 1300 µs: com o rotor completo, 1250 µs
/// deram ~660 RPM (33 FPS) por 5–10 min sem dano; 1300 µs ainda fica abaixo
/// de 1800 RPM. Registrar pulso, tensão e RPM medidos antes de subir o teto e
/// de marcar [`CEILING_MEASURED`].
pub const CEILING_US: u16 = 1300;
/// Passa a `true` junto com o [`CEILING_US`] medido; enquanto for `false`,
/// o firmware avisa na energização.
pub const CEILING_MEASURED: bool = false;

/// CHUTE: pulso da partida opcional, limitado ao mesmo teto de regime.
/// O teto de teste também vale no overshoot; o padrão continua linear.
pub const KICK_US: u16 = CEILING_US;
/// Duração do chute no modo overshoot; ignorada no modo linear (padrão).
/// A tecla `k` o encerra antes.
pub const INITIAL_KICK_MS: u32 = 2_000;

/// SUBIDA: do PPM mínimo ao alvo (linear) ou ao chute (overshoot), em pelo
/// menos 3 s. É o valor ao ligar; `r` alonga até [`MAX_RAMP_MS`].
pub const MIN_RAMP_MS: u32 = 3_000;
pub const INITIAL_RAMP_MS: u32 = MIN_RAMP_MS;
/// DESCIDA depois do chute: na inclinação do chute ao PPM mínimo em 6 s
/// (~34 µs/s). Mais lenta deixa o rotor acelerar mais no chute; mais rápida
/// devolve mais energia à fonte.
pub const FALL_MS: u32 = 6_000;
/// AJUSTES em giro e PARADA SUAVE: na inclinação do chute ao PPM mínimo em
/// 12 s (~17 µs/s), a mesma dos ajustes antes do chute.
pub const ADJUST_MS: u32 = 12_000;

/// ARMAÇÃO: pulso de parada por ~2 s antes de qualquer comando.
pub const ARMING_MS: u32 = 2_000;

/// Alvo ao ligar: destino da partida (~590 RPM a 10 V, ~690 a 12 V, pelo
/// modelo); o regime se sobe pelo console.
pub const INITIAL_TARGET_US: u16 = 1200;

/// Passos das teclas `+`/`-` e `>`/`<`, em µs.
pub const NUDGE_COARSE_US: i16 = 5;
pub const NUDGE_FINE_US: i16 = 1;

/// Filtro de repique: a parada reage mais rápido que a partida.
pub const START_DEBOUNCE_MS: u32 = 50;
pub const STOP_DEBOUNCE_MS: u32 = 10;

/// WATCHDOG: sem alimentação por este tempo, o chip reinicia por inteiro,
/// o LEDC para e o ESC desliga o motor (05 §8.2).
pub const WATCHDOG_MS: u64 = 500;

/// Registro na serial: uma linha por período, em giro e parado.
pub const LOG_RUNNING_MS: u32 = 200;
pub const LOG_IDLE_MS: u32 = 5_000;

pub const LIMITS: Limits = Limits {
    stop_us: STOP_US,
    ppm_min_us: PPM_MIN_US,
    ppm_max_us: PPM_MAX_US,
    target_min_us: TARGET_MIN_US,
    ceiling_us: CEILING_US,
    kick_us: KICK_US,
    min_ramp_ms: MIN_RAMP_MS,
    fall_ms: FALL_MS,
    adjust_ms: ADJUST_MS,
    arming_ms: ARMING_MS,
};

const _: () = {
    assert!(LIMITS.is_valid());
    assert!(INITIAL_TARGET_US >= TARGET_MIN_US && INITIAL_TARGET_US <= CEILING_US);
    assert!(INITIAL_RAMP_MS >= MIN_RAMP_MS && INITIAL_RAMP_MS <= MAX_RAMP_MS);
    assert!(INITIAL_KICK_MS <= MAX_KICK_MS);
    // O maior pulso cabe no período.
    assert!((PPM_MAX_US as u32) * PWM_FREQ_HZ < 1_000_000);
    assert!(PWM_BITS >= 14 && PWM_BITS <= 20);
    assert!(NUDGE_COARSE_US > 0 && NUDGE_COARSE_US <= 25 && NUDGE_FINE_US > 0);
    assert!(STOP_DEBOUNCE_MS <= START_DEBOUNCE_MS);
    // Folga sobre uma volta do laço (1 ms), sem deixar o motor sem dono.
    assert!(WATCHDOG_MS >= 100 && WATCHDOG_MS <= 1_000);
};
