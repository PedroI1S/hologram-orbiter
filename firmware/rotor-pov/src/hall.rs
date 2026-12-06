//! Sincronismo angular pelo sensor Hall A3144 no GPIO3 (borda de descida).
//!
//! Usa interrupção de hardware no GPIO3 para registrar o instante exato da
//! passagem pelo ímã (~1 µs de precisão), mesmo durante transferências SPI/DMA.
//! O período de volta é suavizado por EMA (7/8 anterior + 1/8 atual) em regime,
//! acompanhando acelerações/frenagens (> 15% de variação) imediatamente.

use core::cell::RefCell;

use critical_section::Mutex;
use esp_hal::{
    gpio::{Event, Input, InputConfig, Io, Pull},
    handler,
    peripherals::{GPIO3, IO_MUX},
    time::Instant,
};

#[cfg(not(feature = "simular-giro"))]
use crate::config::HALL_TIMEOUT_US;
use crate::config::{
    HALL_DEBOUNCE_US, HALL_OFFSET_COLS, MAX_PERIOD_US, MIN_PERIOD_US, NUM_COLS, ROTATION_CCW,
};
#[cfg(feature = "simular-giro")]
use crate::config::SIMULATED_PERIOD_US;

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub struct HallSnapshot {
    pub last_edge_us: u64,
    pub period_us: u64,
    pub pulses: u32,
}

struct HallState {
    pin: Option<Input<'static>>,
    last_edge_us: u64,
    period_us: u64,
    pulses: u32,
}

static HALL_STATE: Mutex<RefCell<HallState>> = Mutex::new(RefCell::new(HallState {
    pin: None,
    last_edge_us: 0,
    period_us: 0,
    pulses: 0,
}));

#[handler]
fn gpio_isr() {
    let now_us = Instant::now().duration_since_epoch().as_micros();
    critical_section::with(|cs| {
        let mut st = HALL_STATE.borrow_ref_mut(cs);
        if let Some(pin) = st.pin.as_mut() {
            if !pin.is_interrupt_set() {
                return;
            }
            pin.clear_interrupt();
        } else {
            return;
        }

        let dt = now_us.saturating_sub(st.last_edge_us);
        if st.pulses > 0 && dt < HALL_DEBOUNCE_US {
            return;
        }

        if st.pulses > 0 && dt >= MIN_PERIOD_US && dt <= MAX_PERIOD_US * 2 {
            if st.period_us == 0 {
                st.period_us = dt;
            } else {
                let diff = dt.abs_diff(st.period_us);
                // Se a rotação mudou > 15% (partida/frenagem), acompanha direto.
                if diff * 7 > st.period_us {
                    st.period_us = dt;
                } else {
                    st.period_us = (st.period_us * 7 + dt) / 8;
                }
            }
        }

        st.last_edge_us = now_us;
        st.pulses = st.pulses.wrapping_add(1);
    });
}

/// Configura o GPIO3 com interrupção na borda de descida (A3144 ativo-baixo).
/// Pull-up externo de 10 kΩ ao 3V3 já está na placa de interface.
pub fn init(io_mux: IO_MUX<'static>, gpio3: GPIO3<'static>) {
    let mut io = Io::new(io_mux);
    io.set_interrupt_handler(gpio_isr);

    let mut hall = Input::new(gpio3, InputConfig::default().with_pull(Pull::None));
    critical_section::with(|cs| {
        hall.listen(Event::FallingEdge);
        HALL_STATE.borrow_ref_mut(cs).pin = Some(hall);
    });
}

/// Lê um retrato consistente do estado do sensor Hall.
#[inline]
pub fn snapshot() -> HallSnapshot {
    critical_section::with(|cs| {
        let st = HALL_STATE.borrow_ref(cs);
        HallSnapshot {
            last_edge_us: st.last_edge_us,
            period_us: st.period_us,
            pulses: st.pulses,
        }
    })
}

/// Retorna `(coluna_0_a_179, rpm_estimado)` se o rotor estiver girando dentro
/// da faixa POV (`300..=3000 RPM`), ou `None` se estiver parado/lento.
#[inline]
pub fn current_column(now_us: u64) -> Option<(usize, u32)> {
    #[cfg(feature = "simular-giro")]
    {
        let elapsed = now_us % SIMULATED_PERIOD_US;
        let raw_col = ((elapsed * NUM_COLS as u64) / SIMULATED_PERIOD_US) as usize % NUM_COLS;
        let col = map_column(raw_col);
        let rpm = (60_000_000 / SIMULATED_PERIOD_US) as u32;
        return Some((col, rpm));
    }

    #[cfg(not(feature = "simular-giro"))]
    {
        let snap = snapshot();
        if snap.pulses < 2 || snap.period_us < MIN_PERIOD_US || snap.period_us > MAX_PERIOD_US {
            return None;
        }
        let elapsed = now_us.saturating_sub(snap.last_edge_us);
        if elapsed > HALL_TIMEOUT_US {
            return None;
        }
        let raw_col = ((elapsed * NUM_COLS as u64) / snap.period_us) as usize % NUM_COLS;
        let col = map_column(raw_col);
        let rpm = (60_000_000 / snap.period_us) as u32;
        Some((col, rpm))
    }
}

#[inline(always)]
fn map_column(raw_col: usize) -> usize {
    let dir_col = if ROTATION_CCW {
        raw_col
    } else {
        (NUM_COLS - raw_col) % NUM_COLS
    };
    (dir_col + HALL_OFFSET_COLS) % NUM_COLS
}
