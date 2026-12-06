//! Sonda fixa: CLK (GPIO10) em 3,3 V e os três DATA (GPIO6/5/7) em 0 V, para medir com multímetro.
//! Saída esperada do 74AHCT125: pino 3 (CLK) ≈ 5 V; pinos 6/8/11 (DATA) ≈ 0 V.
#![no_std]
#![no_main]
use esp_hal::{delay::Delay, gpio::{Level, Output, OutputConfig}, main};
use esp_println::println;

esp_bootloader_esp_idf::esp_app_desc!();

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    esp_hal::system::software_reset()
}

#[main]
fn main() -> ! {
    let p = esp_hal::init(esp_hal::Config::default());
    let cfg = OutputConfig::default();
    let _clk = Output::new(p.GPIO10, Level::Low, cfg);
    let _d1 = Output::new(p.GPIO6, Level::High, cfg);
    let _d2 = Output::new(p.GPIO5, Level::High, cfg);
    let _d3 = Output::new(p.GPIO7, Level::High, cfg);
    let d = Delay::new();
    loop {
        println!("SONDA FIXA: CLK GPIO10 = 0 V; DATA GPIO6/5/7 = 3,3 V (ALTO)");
        d.delay_millis(2000);
    }
}
