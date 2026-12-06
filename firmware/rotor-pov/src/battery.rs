//! Leitura e proteção da bateria 2S LiFePO4 no GPIO0 (divisor 150 kΩ / 47 kΩ).

use esp_hal::{
    Blocking,
    analog::adc::{Adc, AdcCalCurve, AdcConfig, AdcPin, Attenuation},
    peripherals::{ADC1, GPIO0},
};

use crate::{
    config::{
        BAT_CHEIA_MV, BAT_USB_MV, BAT_VAZIA_MV, BLACK, DIVISOR_DEN, DIVISOR_NUM, IDLE_BRIGHTNESS,
        NUM_LEDS,
    },
    quad_spi::QuadStrips,
};

pub struct BatteryMonitor<'d> {
    adc: Adc<'d, ADC1<'d>, Blocking>,
    pin: AdcPin<GPIO0<'d>, ADC1<'d>, AdcCalCurve<ADC1<'d>>>,
    ema_mv: u32,
}

impl<'d> BatteryMonitor<'d> {
    pub fn new(adc1: ADC1<'d>, gpio0: GPIO0<'d>) -> Self {
        let mut cfg = AdcConfig::new();
        let pin = cfg.enable_pin_with_cal::<_, AdcCalCurve<ADC1>>(gpio0, Attenuation::_11dB);
        let adc = Adc::new(adc1, cfg);
        let mut mon = Self {
            adc,
            pin,
            ema_mv: 0,
        };
        mon.ema_mv = mon.read_average_64();
        mon
    }

    /// Média de 64 amostras (uso no boot / parado).
    pub fn read_average_64(&mut self) -> u32 {
        let mut sum = 0u32;
        for _ in 0..64 {
            sum += self.read_raw_pin_mv();
        }
        let mv = (sum / 64) * DIVISOR_NUM / DIVISOR_DEN;
        self.ema_mv = mv;
        mv
    }

    /// Amostra rápida única com filtro EMA (para rodar durante o giro sem travar).
    pub fn poll_fast(&mut self) -> u32 {
        let mv = self.read_raw_pin_mv() * DIVISOR_NUM / DIVISOR_DEN;
        if self.ema_mv == 0 {
            self.ema_mv = mv;
        } else {
            self.ema_mv = (self.ema_mv * 7 + mv) / 8;
        }
        self.ema_mv
    }

    /// Retorna `true` se estiver na bateria (não no USB) e abaixo do corte (6,0 V).
    #[inline]
    pub fn is_low_battery(&self) -> bool {
        (BAT_USB_MV..BAT_VAZIA_MV).contains(&self.ema_mv)
    }

    #[inline]
    pub fn is_on_usb(&self) -> bool {
        self.ema_mv < BAT_USB_MV
    }

    #[inline]
    pub fn last_mv(&self) -> u32 {
        self.ema_mv
    }

    fn read_raw_pin_mv(&mut self) -> u32 {
        loop {
            if let Ok(v) = self.adc.read_oneshot(&mut self.pin) {
                return v as u32;
            }
        }
    }
}

/// Mostra o medidor de carga nas 3 fitas (igual ao teste-fitas-c3).
pub fn show_boot_gauge(strips: &mut QuadStrips<'_>, mv: u32) {
    let n = if mv <= BAT_VAZIA_MV {
        1
    } else {
        (((mv - BAT_VAZIA_MV) * NUM_LEDS as u32) / (BAT_CHEIA_MV - BAT_VAZIA_MV))
            .clamp(1, NUM_LEDS as u32) as usize
    };
    let color = if mv > 6400 {
        (0, 160, 0)
    } else if mv > 6200 {
        (160, 120, 0)
    } else {
        (180, 0, 0)
    };
    strips.send(IDLE_BRIGHTNESS, |_, y| if y < n { color } else { BLACK });
}
