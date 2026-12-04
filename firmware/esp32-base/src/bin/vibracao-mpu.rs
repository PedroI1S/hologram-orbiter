//! Ensaio de vibração (plano 04, C0): lê um MPU6050 a 1 kHz e manda tudo pela serial.
//!
//! Ligação (módulo GY-521): VCC → 3V3, GND → GND, SDA → GPIO21, SCL → GPIO22,
//! AD0 solto ou no GND (endereço 0x68). INT não é usado.
//!
//! Segurança: este programa NÃO gera o sinal do ESC. O GPIO25 fica em nível baixo,
//! sem pulsos, então o ESC não arma e o motor não gira. Para voltar ao controle do
//! motor, gravar de novo o programa normal (`cargo run --release`).
//!
//! Serial a 921600 baud. Primeiro sai uma linha de texto que começa com "MPU6050"
//! (escalas e taxa); depois, um quadro binário de 20 bytes por amostra:
//!   A5 5A | seq u16 | t_us u32 | ax ay az gx gy gz i16  (tudo little-endian)
//! O script `Hologram_Orbiter_v4/scripts/ensaio_vibracao.py` grava e analisa.
#![no_std]
#![no_main]
use esp_hal::{
    clock::CpuClock,
    gpio::{Level, Output, OutputConfig},
    i2c::master::{Config as I2cConfig, I2c},
    main,
    rtc_cntl::{Rtc, RwdtStage},
    time::{Duration, Instant, Rate},
    timer::timg::{MwdtStage, TimerGroup},
    uart::{self, Uart},
};

esp_bootloader_esp_idf::esp_app_desc!();

const BAUD: u32 = 921_600;
const ADDR: u8 = 0x68;
// Faixas: ±2 g e ±250 °/s dão a maior resolução para o ensaio de impacto.
// Para ensaios girando, se saturar, trocar para ACCEL_FS = 1 (±4 g) e GYRO_FS = 1 (±500 °/s).
const ACCEL_FS: u8 = 0; // 0: ±2 g, 1: ±4 g, 2: ±8 g, 3: ±16 g
const GYRO_FS: u8 = 0; // 0: ±250, 1: ±500, 2: ±1000, 3: ±2000 °/s
// DLPF_CFG = 1: banda de 184 Hz (acel.) / 188 Hz (giro) e giroscópio a 1 kHz.
// Cobre o modo de flexão esperado em 90–140 Hz; Nyquist em 500 Hz.
const DLPF_CFG: u8 = 1;
const SMPLRT_DIV: u8 = 0; // 1 kHz / (1 + 0) = 1 kHz
const WATCHDOG_MS: u64 = 500;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    esp_hal::system::software_reset()
}

fn write_all(serial: &mut Uart<'_, esp_hal::Blocking>, mut data: &[u8]) {
    while !data.is_empty() {
        match serial.write(data) {
            Ok(n) => data = &data[n..],
            Err(_) => return,
        }
    }
}

fn write_line(serial: &mut Uart<'_, esp_hal::Blocking>, args: core::fmt::Arguments) {
    struct Buf<'a>(&'a mut [u8], usize);
    impl core::fmt::Write for Buf<'_> {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let b = s.as_bytes();
            let n = b.len().min(self.0.len() - self.1);
            self.0[self.1..self.1 + n].copy_from_slice(&b[..n]);
            self.1 += n;
            Ok(())
        }
    }
    let mut raw = [0u8; 300];
    let mut buf = Buf(&mut raw, 0);
    let _ = core::fmt::write(&mut buf, args);
    let n = buf.1;
    write_all(serial, &raw[..n]);
    write_all(serial, b"\n");
}

#[main]
fn main() -> ! {
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));

    // ESC: nível baixo fixo, sem pulsos. Nada de girar com este programa.
    let _esc_quiet = Output::new(peripherals.GPIO25, Level::Low, OutputConfig::default());

    let timg0 = TimerGroup::new(peripherals.TIMG0);
    let mut tg_wdt = timg0.wdt;
    tg_wdt.set_timeout(MwdtStage::Stage0, Duration::from_millis(WATCHDOG_MS));
    tg_wdt.enable();
    let mut rtc = Rtc::new(peripherals.RTC_TIMER);
    rtc.rwdt.set_timeout(RwdtStage::Stage0, Duration::from_millis(WATCHDOG_MS));
    rtc.rwdt.enable();

    let mut serial = Uart::new(peripherals.UART0, uart::Config::default().with_baudrate(BAUD))
        .unwrap()
        .with_rx(peripherals.GPIO3)
        .with_tx(peripherals.GPIO1);

    let mut i2c = I2c::new(peripherals.I2C0, I2cConfig::default().with_frequency(Rate::from_khz(400)))
        .unwrap()
        .with_sda(peripherals.GPIO21)
        .with_scl(peripherals.GPIO22);

    // Espera o sensor responder; enquanto não responde, avisa a cada 0,5 s.
    let whoami = loop {
        tg_wdt.feed();
        rtc.rwdt.feed();
        let mut id = [0u8];
        if i2c.write_read(ADDR, &[0x75], &mut id).is_ok() {
            break id[0];
        }
        write_line(&mut serial, format_args!("ERRO MPU6050 nao responde em 0x68 (SDA=GPIO21, SCL=GPIO22)"));
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(250) {}
    };

    let setup: [(u8, u8); 6] = [
        (0x6B, 0x80),              // PWR_MGMT_1: reset
        (0x6B, 0x01),              // acorda, relógio do PLL do giro X
        (0x1A, DLPF_CFG),          // CONFIG
        (0x19, SMPLRT_DIV),        // SMPLRT_DIV
        (0x1B, GYRO_FS << 3),      // GYRO_CONFIG
        (0x1C, ACCEL_FS << 3),     // ACCEL_CONFIG
    ];
    for (k, (reg, val)) in setup.iter().enumerate() {
        let _ = i2c.write(ADDR, &[*reg, *val]);
        let t = Instant::now();
        let wait = if k == 0 { 100 } else { 5 };
        while t.elapsed() < Duration::from_millis(wait) {}
        tg_wdt.feed();
        rtc.rwdt.feed();
    }
    // O bit "dado pronto" (INT_STATUS) não acende em alguns módulos (visto em 2026-12-01),
    // então a leitura vai pela FIFO: o sensor empilha cada amostra a 1 kHz e a gente esvazia.
    for (reg, val) in [(0x23u8, 0x00u8), (0x6A, 0x04), (0x6A, 0x40), (0x23, 0x78)] {
        // FIFO_EN off, USER_CTRL: reseta FIFO, liga FIFO, FIFO_EN: acel + giro XYZ (12 bytes)
        let _ = i2c.write(ADDR, &[reg, val]);
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(2) {}
    }

    let accel_lsb_per_g = 16384u32 >> ACCEL_FS;
    let gyro_lsb_per_dps_x10 = [1310u32, 655, 328, 164][GYRO_FS as usize];
    write_line(
        &mut serial,
        format_args!(
            "MPU6050 whoami=0x{:02x} taxa_hz=1000 dlpf={} accel_lsb_g={} gyro_lsb_dps_x10={} quadro=20",
            whoami, DLPF_CFG, accel_lsb_per_g, gyro_lsb_per_dps_x10
        ),
    );

    let start = Instant::now();
    let mut seq: u16 = 0;
    let mut last_header = Instant::now();
    let mut last_frame = Instant::now();
    let (mut i2c_err, mut overflows) = (0u32, 0u32);
    loop {
        tg_wdt.feed();
        rtc.rwdt.feed();
        // Repete o cabeçalho a cada 5 s, para quem abrir a serial no meio.
        if last_header.elapsed() >= Duration::from_secs(5) {
            last_header = Instant::now();
            write_line(
                &mut serial,
                format_args!(
                    "MPU6050 whoami=0x{:02x} taxa_hz=1000 dlpf={} accel_lsb_g={} gyro_lsb_dps_x10={} quadro=20",
                    whoami, DLPF_CFG, accel_lsb_per_g, gyro_lsb_per_dps_x10
                ),
            );
            if last_frame.elapsed() >= Duration::from_secs(1) {
                let mut d = [0u8; 14];
                let _ = i2c.write_read(ADDR, &[0x3B], &mut d);
                let mut r = [0u8; 8];
                for (k, reg) in [0x19u8, 0x1A, 0x1B, 0x1C, 0x23, 0x6A, 0x6B, 0x6C].iter().enumerate() {
                    let mut v = [0u8];
                    let _ = i2c.write_read(ADDR, &[*reg], &mut v);
                    r[k] = v[0];
                }
                write_line(
                    &mut serial,
                    format_args!(
                        "ERRO sem amostras na FIFO: i2c_erros={} estouros={} dados={:02x?} regs19,1A,1B,1C,23,6A,6B,6C={:02x?}",
                        i2c_err, overflows, d, r
                    ),
                );
            }
        }
        let mut cnt = [0u8; 2];
        if i2c.write_read(ADDR, &[0x72], &mut cnt).is_err() {
            i2c_err = i2c_err.wrapping_add(1);
            continue;
        }
        let t_read = start.elapsed().as_micros() as u32;
        let bytes = u16::from_be_bytes(cnt) as usize;
        if bytes >= 1008 {
            // FIFO quase cheia (1024 B): perdeu amostras. Zera e marca o salto no seq.
            overflows = overflows.wrapping_add(1);
            let _ = i2c.write(ADDR, &[0x6A, 0x44]);
            seq = seq.wrapping_add((bytes / 12) as u16);
            continue;
        }
        let n = bytes / 12;
        if n == 0 {
            continue;
        }
        // Lê de até 8 amostras por vez (96 B) para não segurar o barramento.
        let mut done = 0;
        while done < n {
            let k = (n - done).min(8);
            let mut buf = [0u8; 96];
            if i2c.write_read(ADDR, &[0x74], &mut buf[..12 * k]).is_err() {
                i2c_err = i2c_err.wrapping_add(1);
                break;
            }
            for s in 0..k {
                let idx = done + s;
                // Tempo pelo relógio da ESP: a última amostra da FIFO é a mais recente.
                let t_us = t_read.wrapping_sub(((n - 1 - idx) as u32) * 1000);
                let mut frame = [0u8; 20];
                frame[0] = 0xA5;
                frame[1] = 0x5A;
                frame[2..4].copy_from_slice(&seq.to_le_bytes());
                frame[4..8].copy_from_slice(&t_us.to_le_bytes());
                // FIFO: ax ay az gx gy gz em big-endian; o quadro sai little-endian.
                for c in 0..6 {
                    let o = 12 * s + 2 * c;
                    let v = i16::from_be_bytes([buf[o], buf[o + 1]]);
                    frame[8 + 2 * c..10 + 2 * c].copy_from_slice(&v.to_le_bytes());
                }
                write_all(&mut serial, &frame);
                seq = seq.wrapping_add(1);
            }
            done += k;
        }
        last_frame = Instant::now();
    }
}
