//! Ensaio de bancada do sensor Hall e do medidor de bateria do ESP32-C3 do rotor
//! (esquema 05 §1 e §3).
//!
//! | Sinal  | ESP32-C3     | Ligação                                                     |
//! |--------|--------------|-------------------------------------------------------------|
//! | ÍNDICE | GPIO3        | A3144 OUT (coletor aberto) + pull-up 10 kΩ ao 3V3            |
//! | V_BAT  | GPIO0 (ADC1) | divisor 150 kΩ / 47 kΩ + 100 nF ao GND (1,72 V @ 7,2 V)     |
//!
//! A cada 500 ms imprime uma linha:
//!   HALL <ALTO|BAIXO> pulsos=<n> rpm=<..> | BAT pino=<mV> bat=<V> cel=<V> <estado>
//! BAIXO = ímã na frente do sensor (o A3144 puxa a saída ao GND com o polo sul).
//! Cada passagem do ímã soma um pulso (borda de descida, filtro de 200 µs).
//!
//! Registro na flash (para rodar só na bateria, sem USB): a partir do boot grava
//! uma amostra a cada 2 s no primeiro minuto e depois a cada 30 s, em
//! 0x3F0000..0x400000 (fim da partição do app, longe do programa). Cada amostra
//! tem 8 bytes: u32 (0xB7 << 24 | boot << 16 | t_s) e u32 (pulsos << 16 | pino_mV),
//! little-endian. Ler e zerar pelo Mac:
//!   espflash read-flash --chip esp32c3 0x3F0000 0x10000 bat.bin
//!   python3 Hologram_Orbiter_v4/scripts/ler_registro_bateria.py bat.bin
//!   espflash erase-region --chip esp32c3 0x3F0000 0x10000
//!
//! Ensaio de rotação: a cada segundo em que houve pulso grava também um
//! registro 0xB8: u32 (0xB8 << 24 | boot << 16 | t_s) e
//! u32 (pulsos_no_segundo << 24 | menor_intervalo << 12 | maior_intervalo),
//! intervalos em unidades de 100 µs (até 409 ms). Pulso perdido aparece como
//! maior ≈ 2 × menor; pulso dobrado, como menor muito curto. Girando
//! (intervalo < 200 ms) as fitas não piscam, para não atrasar a leitura.
//!
//! As fitas começam apagadas. Enquanto o ímã está na frente (BAIXO), acendem
//! fracas (brilho 2/31) em vermelho, verde e azul em rodízio a cada passagem;
//! quando o ímã sai, apagam. Serve para validar a polaridade do ímã sem a serial.
#![no_std]
#![no_main]

use esp_hal::{
    analog::adc::{Adc, AdcCalCurve, AdcConfig, Attenuation},
    delay::Delay,
    gpio::{Input, InputConfig, Level, Output, OutputConfig, Pull},
    main,
    peripherals::ADC1,
    time::{Duration, Instant},
};
use esp_println::println;
use esp_storage::FlashStorage;

/// Área do registro: últimos 64 KB da flash de 4 MB.
const REG_INICIO: u32 = 0x3F_0000;
const REG_FIM: u32 = 0x40_0000;
const REG_MAGICO: u32 = 0xB7;
const REG_ROTACAO: u32 = 0xB8;

esp_bootloader_esp_idf::esp_app_desc!();

/// Divisor do V_BAT: (150 k + 47 k) / 47 k.
const DIVISOR_NUM: u32 = 197;
const DIVISOR_DEN: u32 = 47;
/// 2S LiFe: 3,6 V/célula cheia, 3,3 nominal, 2,9 V/célula como limite de uso (5,8 V).
const CELULAS: u32 = 2;
const NUM_LEDS: usize = 29;
/// Filtro do Hall: ignora bordas a menos de 200 µs da anterior (5000 pulsos/s no máximo).
const FILTRO_US: u64 = 200;

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    println!("\n# PANICO: {info}");
    esp_hal::system::software_reset()
}

/// Brilho global (0..=31) do aviso de ímã: baixo, para caber no 5 V do USB (~0,1 A nas três fitas).
const BRILHO_IMA: u8 = 2;
/// Cor por passagem do ímã: vermelho, verde, azul, em rodízio (mostra que cada passagem contou).
const CORES: [(u8, u8, u8); 3] = [(255, 0, 0), (0, 255, 0), (0, 0, 255)];

/// Um quadro APA102 igual nas três fitas (CLK comum, um DATA por painel).
fn quadro(clk: &mut Output, data: &mut [Output; 3], d: &Delay, (r, g, b): (u8, u8, u8), brilho: u8) {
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
    for _ in 0..NUM_LEDS {
        byte(0xE0 | (brilho & 0x1F), clk, data);
        byte(b, clk, data);
        byte(g, clk, data);
        byte(r, clk, data);
    }
    for _ in 0..(NUM_LEDS / 16 + 4) {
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
    quadro(&mut clk, &mut data, &d, (0, 0, 0), 0);

    // Pull-up externo de 10 kΩ já está na placa; o interno fica desligado
    // para medir o que a placa realmente faz.
    let hall = Input::new(p.GPIO3, InputConfig::default().with_pull(Pull::None));

    let mut adc_cfg = AdcConfig::new();
    let mut vbat_pin = adc_cfg.enable_pin_with_cal::<_, AdcCalCurve<ADC1>>(p.GPIO0, Attenuation::_11dB);
    let mut adc = Adc::new(p.ADC1, adc_cfg);

    // Registro: acha o fim (primeira palavra apagada) e o número do último boot.
    let mut flash = FlashStorage::new(p.FLASH);
    let mut pos = REG_INICIO;
    let mut boot: u32 = 0;
    while pos < REG_FIM {
        let mut w = [0u8; 4];
        if flash.read(pos, &mut w).is_err() {
            break;
        }
        let w = u32::from_le_bytes(w);
        if w == 0xFFFF_FFFF {
            break;
        }
        if w >> 24 == REG_MAGICO || w >> 24 == REG_ROTACAO {
            boot = boot.max((w >> 16 & 0xFF) + 1);
        }
        pos += 8;
    }
    let boot = boot & 0xFF;
    println!("REGISTRO: boot {boot}, {} amostras ja gravadas", (pos - REG_INICIO) / 8);
    let inicio = Instant::now();
    let mut proxima_gravacao_s: u64 = 1;

    println!("TESTE-HALL-BATERIA: Hall=GPIO3 (BAIXO = ima), V_BAT=GPIO0, divisor {DIVISOR_NUM}/{DIVISOR_DEN}");

    let mut pulsos: u32 = 0;
    let mut ultimo_nivel = hall.is_high();
    if !ultimo_nivel {
        // Já ligou com o ímã na frente: acende logo, senão só acenderia na próxima passagem.
        quadro(&mut clk, &mut data, &d, CORES[0], BRILHO_IMA);
    }
    let mut ultima_borda = Instant::now();
    let mut periodo_us: u64 = 0;
    let mut ultimo_relato = Instant::now();
    let (mut soma_mv, mut n_mv) = (0u32, 0u32);
    // Estatística de rotação do segundo corrente.
    let mut seg_inicio = Instant::now();
    let (mut seg_pulsos, mut seg_min_us, mut seg_max_us) = (0u32, u64::MAX, 0u64);

    loop {
        // Hall: varredura contínua, borda de descida = ímã chegando.
        let nivel = hall.is_high();
        if ultimo_nivel && !nivel {
            let agora = Instant::now();
            let dt = (agora - ultima_borda).as_micros();
            if dt >= FILTRO_US {
                if pulsos > 0 {
                    periodo_us = dt;
                    if dt < 2_000_000 {
                        seg_min_us = seg_min_us.min(dt);
                        seg_max_us = seg_max_us.max(dt);
                    }
                }
                seg_pulsos += 1;
                pulsos = pulsos.wrapping_add(1);
                ultima_borda = agora;
            }
        }
        // Girando (intervalo < 200 ms) não pisca: o quadro leva ~2 ms e atrasaria a varredura.
        let girando = periodo_us > 0 && periodo_us < 200_000 && ultima_borda.elapsed() < Duration::from_secs(1);
        if nivel != ultimo_nivel && !girando {
            // Ímã na frente (BAIXO): acende na cor da passagem; saiu: apaga.
            let cor = if nivel { (0, 0, 0) } else { CORES[(pulsos.wrapping_sub(1) % 3) as usize] };
            quadro(&mut clk, &mut data, &d, cor, BRILHO_IMA);
        }
        ultimo_nivel = nivel;

        // Bateria: uma conversão por volta do laço, média até o relatório.
        if let Ok(mv) = adc.read_oneshot(&mut vbat_pin) {
            soma_mv += mv as u32;
            n_mv += 1;
        }

        if seg_inicio.elapsed() >= Duration::from_secs(1) {
            seg_inicio = Instant::now();
            if seg_pulsos > 0 && pos + 8 <= REG_FIM {
                let t_s = inicio.elapsed().as_secs();
                let (mn, mx) = if seg_max_us > 0 { (seg_min_us / 100, seg_max_us / 100) } else { (0, 0) };
                let w0 = REG_ROTACAO << 24 | boot << 16 | (t_s.min(0xFFFF) as u32);
                let w1 = seg_pulsos.min(0xFF) << 24 | (mn.min(0xFFF) as u32) << 12 | mx.min(0xFFF) as u32;
                let mut reg = [0u8; 8];
                reg[..4].copy_from_slice(&w0.to_le_bytes());
                reg[4..].copy_from_slice(&w1.to_le_bytes());
                if flash.write_nor(pos, &reg).is_ok() {
                    pos += 8;
                }
                println!("ROTACAO t={t_s} s pulsos={seg_pulsos} intervalo min={} max={} us", seg_min_us.min(9_999_999), seg_max_us);
            }
            seg_pulsos = 0;
            seg_min_us = u64::MAX;
            seg_max_us = 0;
        }

        if ultimo_relato.elapsed() >= Duration::from_millis(500) {
            ultimo_relato = Instant::now();
            // Sem pulso há mais de 2 s: rotação considerada zero.
            let rpm_x10 = if periodo_us > 0 && ultima_borda.elapsed() < Duration::from_secs(2) {
                600_000_000 / periodo_us
            } else {
                0
            };
            let pino_mv = if n_mv > 0 { soma_mv / n_mv } else { 0 };
            let bat_mv = pino_mv * DIVISOR_NUM / DIVISOR_DEN;
            let cel_mv = bat_mv / CELULAS;
            let estado = match cel_mv {
                0..=500 => "SEM BATERIA? (pino ~0 V)",
                501..=2899 => "BAIXA: recarregar",
                2900..=3199 => "fraca",
                3200..=3450 => "ok",
                3451..=3700 => "cheia",
                _ => "ACIMA DO ESPERADO: conferir divisor",
            };
            println!(
                "HALL {} pulsos={} rpm={}.{} | BAT pino={} mV bat={}.{:02} V cel={}.{:02} V {} (n={})",
                if nivel { "ALTO " } else { "BAIXO" },
                pulsos,
                rpm_x10 / 10,
                rpm_x10 % 10,
                pino_mv,
                bat_mv / 1000,
                bat_mv % 1000 / 10,
                cel_mv / 1000,
                cel_mv % 1000 / 10,
                estado,
                n_mv
            );
            // Grava na flash: a cada 2 s no 1º minuto, depois a cada 30 s.
            let t_s = inicio.elapsed().as_secs();
            if t_s >= proxima_gravacao_s && pos + 8 <= REG_FIM && n_mv > 0 {
                let w0 = REG_MAGICO << 24 | boot << 16 | (t_s.min(0xFFFF) as u32);
                let w1 = (pulsos.min(0xFFFF)) << 16 | pino_mv.min(0xFFFF);
                let mut reg = [0u8; 8];
                reg[..4].copy_from_slice(&w0.to_le_bytes());
                reg[4..].copy_from_slice(&w1.to_le_bytes());
                match flash.write_nor(pos, &reg) {
                    Ok(()) => pos += 8,
                    Err(_) => println!("REGISTRO: erro ao gravar em 0x{pos:06x}"),
                }
                proxima_gravacao_s = t_s + if t_s < 60 { 2 } else { 30 };
            }
            soma_mv = 0;
            n_mv = 0;
        }
    }
}
