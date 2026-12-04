//! Medidor de bateria do rotor (ESP32-C3): só isso, em repetição.
//!
//! V_BAT no GPIO0 (divisor 150 kΩ / 47 kΩ). A cada 2 s lê a bateria e mostra nas
//! três fitas, fraco (brilho 2/31): LEDs acesos ∝ carga entre 6,0 e 6,8 V;
//! verde > 6,4 V, amarelo > 6,2 V, vermelho abaixo. Abaixo de 6,0 V só o primeiro
//! LED pisca em vermelho: desligar e recarregar (a LiFe não deve passar de 5,8 V).
//! Abaixo de 5,0 V é o 5 V do USB voltando pelo conversor: fitas apagadas.
//! A serial (USB) mostra a tensão a cada leitura.
#![no_std]
#![no_main]

use esp_hal::{
    analog::adc::{Adc, AdcCalCurve, AdcConfig, Attenuation},
    delay::Delay,
    gpio::{Level, Output, OutputConfig},
    main,
    peripherals::ADC1,
};
use esp_println::println;

esp_bootloader_esp_idf::esp_app_desc!();

const NUM_LEDS: usize = 29;
const BRILHO: u8 = 2;
const DIVISOR_NUM: u32 = 197;
const DIVISOR_DEN: u32 = 47;
const BAT_VAZIA_MV: u32 = 6000;
const BAT_CHEIA_MV: u32 = 6800;
const BAT_USB_MV: u32 = 5000;

type Rgb = (u8, u8, u8);

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    println!("\n# PANICO: {info}");
    esp_hal::system::software_reset()
}

/// Quadro APA102 igual nas três fitas: `pixel(i)` dá o RGB do LED i.
fn quadro(clk: &mut Output, data: &mut [Output; 3], d: &Delay, pixel: impl Fn(usize) -> Rgb) {
    let byte = |b: u8, clk: &mut Output, data: &mut [Output; 3]| {
        for bit in (0..8).rev() {
            let nivel = if b >> bit & 1 == 1 { Level::High } else { Level::Low };
            for p in data.iter_mut() {
                p.set_level(nivel);
            }
            d.delay_micros(1);
            clk.set_high();
            d.delay_micros(1);
            clk.set_low();
        }
    };
    for _ in 0..4 {
        byte(0x00, clk, data);
    }
    for i in 0..NUM_LEDS {
        let (r, g, b) = pixel(i);
        byte(0xE0 | BRILHO, clk, data);
        byte(b, clk, data);
        byte(g, clk, data);
        byte(r, clk, data);
    }
    for _ in 0..4 {
        byte(0xFF, clk, data);
    }
    for p in data.iter_mut() {
        p.set_low();
    }
}

#[main]
fn main() -> ! {
    let p = esp_hal::init(esp_hal::Config::default());
    let d = Delay::new();
    let cfg = OutputConfig::default();
    let mut clk = Output::new(p.GPIO10, Level::Low, cfg);
    let mut data = [
        Output::new(p.GPIO6, Level::Low, cfg),
        Output::new(p.GPIO5, Level::Low, cfg),
        Output::new(p.GPIO7, Level::Low, cfg),
    ];
    quadro(&mut clk, &mut data, &d, |_| (0, 0, 0));

    let mut adc_cfg = AdcConfig::new();
    let mut vbat = adc_cfg.enable_pin_with_cal::<_, AdcCalCurve<ADC1>>(p.GPIO0, Attenuation::_11dB);
    let mut adc = Adc::new(p.ADC1, adc_cfg);

    println!("MEDIDOR-BATERIA: V_BAT=GPIO0, divisor {DIVISOR_NUM}/{DIVISOR_DEN}, faixa {BAT_VAZIA_MV}..{BAT_CHEIA_MV} mV");

    let mut pisca = false;
    loop {
        let mut soma = 0u32;
        for _ in 0..256 {
            soma += loop {
                if let Ok(v) = adc.read_oneshot(&mut vbat) {
                    break v as u32;
                }
            };
        }
        let mv = soma / 256 * DIVISOR_NUM / DIVISOR_DEN;

        if mv < BAT_USB_MV {
            println!("BATERIA: {}.{:02} V (USB? fitas apagadas)", mv / 1000, mv % 1000 / 10);
            quadro(&mut clk, &mut data, &d, |_| (0, 0, 0));
        } else if mv < BAT_VAZIA_MV {
            println!("BATERIA: {}.{:02} V BAIXA: desligar e recarregar", mv / 1000, mv % 1000 / 10);
            pisca = !pisca;
            let aceso = pisca;
            quadro(&mut clk, &mut data, &d, |i| if i == 0 && aceso { (200, 0, 0) } else { (0, 0, 0) });
        } else {
            let n = ((mv - BAT_VAZIA_MV) * NUM_LEDS as u32 / (BAT_CHEIA_MV - BAT_VAZIA_MV)).clamp(1, NUM_LEDS as u32) as usize;
            let cor = if mv > 6400 {
                (0, 160, 0)
            } else if mv > 6200 {
                (160, 120, 0)
            } else {
                (180, 0, 0)
            };
            println!("BATERIA: {}.{:02} V, {n}/{NUM_LEDS} LEDs", mv / 1000, mv % 1000 / 10);
            quadro(&mut clk, &mut data, &d, |i| if i < n { cor } else { (0, 0, 0) });
        }
        d.delay_millis(if mv < BAT_VAZIA_MV && mv >= BAT_USB_MV { 1000 } else { 2000 });
    }
}
