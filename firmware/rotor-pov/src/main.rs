//! Firmware POV do rotor — Hologram Orbiter v4.0 (ESP32-C3 Super Mini).
//!
//! Hardware (esquema 05 §1 e §3):
//! - `SPI2 Quad` (DMA): CLK=GPIO10, P1=GPIO6, P2=GPIO5, P3=GPIO7, dummy SIO3=GPIO4
//! - `Hall A3144`:      GPIO3 (borda de descida, pull-up externo 10 kΩ ao 3V3)
//! - `V_BAT`:           GPIO0 (ADC1, divisor 150 kΩ / 47 kΩ)
//! - `ESP-NOW`:         canal Wi-Fi 1 (recebe cenas, texto e imagem 180×29 da base)
//!
//! Compilar e gravar:
//!   cd firmware/rotor-pov && cargo run --release
//!
//! Para testar as cenas na bancada sem girar o rotor (simula 1800 RPM):
//!   cd firmware/rotor-pov && cargo run --release --features simular-giro

#![no_std]
#![no_main]

mod battery;
mod config;
mod font;
mod hall;
mod quad_spi;
mod radio;
mod scenes;

use esp_hal::{
    clock::CpuClock,
    delay::Delay,
    dma_rx_buffer, dma_tx_buffer, main, ram,
    spi::{
        Mode,
        master::{Config as SpiConfig, Spi},
    },
    time::{Instant, Rate},
    timer::timg::TimerGroup,
};
use esp_println::println;
use protocolo_pov::{DisplayMode, WIFI_CHANNEL};

use crate::{
    battery::{BatteryMonitor, show_boot_gauge},
    config::{
        BLACK, GLOBAL_BRIGHTNESS, IDLE_BRIGHTNESS, NUM_COLS, NUM_LEDS, PANEL_COL_OFFSET,
        SPI_CLOCK_MHZ,
    },
    quad_spi::QuadStrips,
    radio::RadioLink,
    scenes::{format_rpm_fps, render_pixel, render_standby},
};

esp_bootloader_esp_idf::esp_app_desc!();

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    println!("\n# PANICO: {info}");
    esp_hal::system::software_reset()
}

#[main]
fn main() -> ! {
    // Clock máximo (160 MHz no ESP32-C3) para renderização e empacotamento < 10 µs.
    let p = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    let delay = Delay::new();

    // Heap para Wi-Fi/ESP-NOW + double-buffer de imagem (2 × 10,4 KB).
    esp_alloc::heap_allocator!(#[ram(reclaimed)] size: 64 * 1024);
    esp_alloc::heap_allocator!(size: 64 * 1024);

    // Escalonador exigido pelo esp-radio (usa TIMG0.timer0 + FROM_CPU_INTR0).
    let timg0 = TimerGroup::new(p.TIMG0);
    esp_rtos::start(timg0.timer0, p.FROM_CPU_INTR0);

    // SPI2 em modo Quad + DMA (496 bytes por quadro → buffer TX de 512 bytes).
    let dma_rx_buf = dma_rx_buffer!(4).unwrap();
    let dma_tx_buf = dma_tx_buffer!(512).unwrap();
    let spi = Spi::new(
        p.SPI2,
        SpiConfig::default()
            .with_frequency(Rate::from_mhz(SPI_CLOCK_MHZ))
            .with_mode(Mode::_0),
    )
    .unwrap()
    .with_sck(p.GPIO10)
    .with_sio0(p.GPIO6)
    .with_sio1(p.GPIO5)
    .with_sio2(p.GPIO7)
    .with_sio3(p.GPIO4)
    .with_dma(p.DMA_CH0)
    .with_buffers(dma_rx_buf, dma_tx_buf);

    let mut strips = QuadStrips::new(spi);
    strips.clear();

    // Sensor Hall no GPIO3 (interrupção na borda de descida).
    hall::init(p.IO_MUX, p.GPIO3);

    // Monitor da bateria 2S LiFePO4 no GPIO0.
    let mut bat = BatteryMonitor::new(p.ADC1, p.GPIO0);
    let boot_mv = bat.last_mv();

    // Enlace ESP-NOW (canal 1, não-bloqueante).
    let mut radio = RadioLink::new(p.WIFI);

    println!(
        "ROTOR-POV v0.2.0: SPI Quad {} MHz | {} LEDs x {} cols | ESP-NOW ch {} | brilho {}/31",
        SPI_CLOCK_MHZ, NUM_LEDS, NUM_COLS, WIFI_CHANNEL, GLOBAL_BRIGHTNESS
    );
    if bat.is_on_usb() {
        println!(
            "BATERIA: {}.{:02} V (USB detectado — brilho limitado a {}/31)",
            boot_mv / 1000,
            (boot_mv % 1000) / 10,
            IDLE_BRIGHTNESS
        );
    } else {
        println!(
            "BATERIA: {}.{:02} V (2S LiFePO4)",
            boot_mv / 1000,
            (boot_mv % 1000) / 10
        );
        show_boot_gauge(&mut strips, boot_mv);
        delay.delay_millis(2500);
        strips.clear();
        delay.delay_millis(200);
    }

    #[cfg(feature = "simular-giro")]
    println!("MODO SIMULACAO: simulando giro a 1800 RPM (feature simular-giro ativa)");

    let mut last_col: usize = usize::MAX;
    let mut pov_active = false;
    let mut pov_start_ms: u64 = 0;

    let mut last_bat_ms: u64 = 0;
    let mut last_telem_ms: u64 = 0;
    let mut last_idle_ms: u64 = 0;
    let mut last_log_ms: u64 = 0;

    loop {
        // Drena pacotes ESP-NOW recebidos (não-bloqueante).
        radio.poll();

        let now_us = Instant::now().duration_since_epoch().as_micros();
        let now_ms = now_us / 1_000;

        // Leitura rápida da bateria a cada 1 s (1 amostra ADC, não trava o POV).
        if now_ms.saturating_sub(last_bat_ms) >= 1_000 {
            last_bat_ms = now_ms;
            bat.poll_fast();
            if bat.is_low_battery() {
                low_battery_shutdown(&mut strips, &mut bat, &delay);
            }
        }

        if let Some((col, rpm)) = hall::current_column(now_us) {
            if !pov_active {
                pov_active = true;
                pov_start_ms = now_ms;
                last_col = usize::MAX;
            }

            if col != last_col {
                last_col = col;
                let elapsed_ms = now_ms.saturating_sub(pov_start_ms);

                // Brilho seguro: limitado no USB; na bateria respeita o comando remoto.
                let brightness = if bat.is_on_usb() {
                    radio.brightness.min(IDLE_BRIGHTNESS)
                } else {
                    radio.brightness
                };

                let cols = [
                    (col + PANEL_COL_OFFSET[0]) % NUM_COLS,
                    (col + PANEL_COL_OFFSET[1]) % NUM_COLS,
                    (col + PANEL_COL_OFFSET[2]) % NUM_COLS,
                ];

                if radio.mode == DisplayMode::CustomImage && radio.has_image {
                    strips.send(brightness, |panel, y| radio.image_pixel(cols[panel], y));
                } else {
                    let mode = radio.mode;
                    let text_rgb = radio.text_rgb;
                    let text = radio.text();
                    let telem = format_rpm_fps(rpm);
                    strips.send(brightness, |panel, y| {
                        render_pixel(mode, cols[panel], y, elapsed_ms, text, text_rgb, &telem)
                    });
                }

                // Envia telemetria (RPM/FPS/bateria) para a base a cada 500 ms (só na col 0)
                if col == 0 && now_ms.saturating_sub(last_telem_ms) >= 500 {
                    last_telem_ms = now_ms;
                    radio.send_telemetry(rpm, bat.last_mv());
                }
            }
        } else {
            if pov_active {
                pov_active = false;
                last_col = usize::MAX;
                strips.clear();
            }

            if now_ms.saturating_sub(last_telem_ms) >= 1_000 {
                last_telem_ms = now_ms;
                radio.send_telemetry(0, bat.last_mv());
            }

            // Modo parado / abaixo de 300 RPM: indicador suave a 25 Hz.
            if now_ms.saturating_sub(last_idle_ms) >= 40 {
                last_idle_ms = now_ms;
                strips.send(IDLE_BRIGHTNESS, |_, y| render_standby(y, now_ms));
            }

            // Telemetria na serial apenas quando parado (nunca atrasa o laço POV).
            if now_ms.saturating_sub(last_log_ms) >= 2_000 {
                last_log_ms = now_ms;
                let snap = hall::snapshot();
                let mv = bat.last_mv();
                println!(
                    "ESPERA | pulsos={} | modo={:?} | rx={} | bat={}.{:02} V",
                    snap.pulses,
                    radio.mode,
                    radio.rx_packets,
                    mv / 1000,
                    (mv % 1000) / 10
                );
            }
        }
    }
}

/// Proteção de descarga profunda da bateria 2S LiFePO4 (< 6,0 V).
fn low_battery_shutdown(
    strips: &mut QuadStrips<'_>,
    bat: &mut BatteryMonitor<'_>,
    delay: &Delay,
) -> ! {
    println!("BATERIA BAIXA (< 6,00 V): POV suspenso, recarregar!");
    loop {
        strips.send(IDLE_BRIGHTNESS, |_, y| {
            if y == 0 { (180, 0, 0) } else { BLACK }
        });
        delay.delay_millis(250);
        strips.clear();
        delay.delay_millis(1750);
        let mv = bat.read_average_64();
        println!(
            "BATERIA BAIXA: {}.{:02} V",
            mv / 1000,
            (mv % 1000) / 10
        );
    }
}
