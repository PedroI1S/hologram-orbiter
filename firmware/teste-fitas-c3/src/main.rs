//! Ensaio de bancada das três fitas HD107S (protocolo APA102) pela placa de
//! interface ponto a ponto (eletronica/interface/MONTAGEM-PONTO-A-PONTO.md).
//!
//! | Sinal    | ESP32-C3 | U1 (74AHCT125) | Destino                    |
//! |----------|----------|----------------|----------------------------|
//! | CLK      | GPIO10   | 2 → 3          | R6/R10/R11 33 Ω → 3 painéis |
//! | DATA P1  | GPIO6    | 5 → 6          | Painel 1                   |
//! | DATA P2  | GPIO5    | 9 → 8          | Painel 2                   |
//! | DATA P3  | GPIO7    | 12 → 11        | Painel 3                   |
//!
//! O clock é comum: os três painéis recebem o mesmo quadro bit a bit, cada
//! um com o seu DATA. Brilho global baixo (4/31): branco pleno ≈ 0,25 A por
//! fita, ≈ 0,75 A com as três.
//!
//! Sequência (repete):
//! 0. Identificação: P1 vermelho, P2 verde, P3 azul, um de cada vez e depois
//!    juntos. Cor no painel errado = DATA trocado.
//! 1. Contagem cumulativa nos três: o último LED aceso é onde a cadeia para.
//! 2. Matiz completa, painéis defasados de 1/3 de volta.
//! 3. Rampa de branco 0..255..0.
//!
//! Bateria (2S LiFe, divisor 150 kΩ / 47 kΩ no GPIO0): ao ligar, mostra por 3 s
//! um medidor nas fitas (LEDs acesos ∝ carga entre 6,0 e 6,8 V; verde > 6,4 V,
//! amarelo > 6,2 V, vermelho abaixo). Confere de novo a cada ciclo: abaixo de
//! 6,0 V a sequência para e só um LED vermelho pisca (recarregar; a LiFe não
//! deve passar de 5,8 V). Abaixo de 5,0 V considera alimentação pelo USB
//! (o 5 V volta pelo conversor) e não mostra nem bloqueia nada.

#![no_std]
#![no_main]

use esp_hal::{
    analog::adc::{Adc, AdcCalCurve, AdcConfig, AdcPin, Attenuation},
    delay::Delay,
    gpio::{Level, Output, OutputConfig},
    main,
    peripherals::{ADC1, GPIO0},
};
use esp_println::println;

esp_bootloader_esp_idf::esp_app_desc!();

/// LEDs por painel (ajuste se o trecho na bancada for diferente).
const NUM_LEDS: usize = 29;

/// Brilho global APA102 (0..=31). A intensidade fina é feita no RGB.
const BRIGHTNESS: u8 = 4;

/// Meio período do clock em µs (1 µs → até ~500 kHz; na prática menos, pelo tempo de chavear os pinos).
/// `--features lento`: 50 µs (~10 kHz), para isolar problema de borda/sinal.
const HALF_BIT_US: u32 = if cfg!(feature = "lento") { 50 } else { 1 };

/// Divisor do V_BAT: (150 k + 47 k) / 47 k.
const DIVISOR_NUM: u32 = 197;
const DIVISOR_DEN: u32 = 47;
/// Faixa do medidor (mV da bateria): vazio e cheio sob a carga das fitas.
const BAT_VAZIA_MV: u32 = 6000;
const BAT_CHEIA_MV: u32 = 6800;
/// Abaixo disto é o 5 V do USB voltando pelo conversor, não a bateria.
const BAT_USB_MV: u32 = 5000;

type Rgb = (u8, u8, u8);
const APAGADO: Rgb = (0, 0, 0);

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    println!("\n# PANICO: {info}");
    esp_hal::system::software_reset()
}

struct Fitas<'a> {
    clk: Output<'a>,
    data: [Output<'a>; 3],
    delay: Delay,
}

impl Fitas<'_> {
    /// Envia um quadro aos três painéis. `pixel(painel, i)` devolve o RGB.
    fn quadro(&mut self, pixel: impl Fn(usize, usize) -> Rgb) {
        for _ in 0..4 {
            self.byte([0x00; 3]);
        }
        for i in 0..NUM_LEDS {
            let c = [pixel(0, i), pixel(1, i), pixel(2, i)];
            self.byte([0xE0 | BRIGHTNESS; 3]);
            self.byte(c.map(|(_, _, b)| b));
            self.byte(c.map(|(_, g, _)| g));
            self.byte(c.map(|(r, _, _)| r));
        }
        // Fim: ≥ NUM_LEDS/2 bordas extras; 4 bytes cobrem até 64 LEDs.
        for _ in 0..4 {
            self.byte([0xFF; 3]);
        }
    }

    fn byte(&mut self, b: [u8; 3]) {
        for bit in (0..8).rev() {
            for (pino, v) in self.data.iter_mut().zip(b) {
                pino.set_level(if (v >> bit) & 1 == 1 { Level::High } else { Level::Low });
            }
            self.delay.delay_micros(HALF_BIT_US);
            self.clk.set_high();
            self.delay.delay_micros(HALF_BIT_US);
            self.clk.set_low();
        }
    }

    fn todos(&mut self, c: Rgb) {
        self.quadro(|_, _| c);
    }
}

/// Média de 64 leituras do V_BAT, já em mV da bateria.
fn bateria_mv<'d>(adc: &mut Adc<'d, ADC1<'d>, esp_hal::Blocking>, pino: &mut AdcPin<GPIO0<'d>, ADC1<'d>, AdcCalCurve<ADC1<'d>>>) -> u32 {
    let mut soma = 0u32;
    for _ in 0..64 {
        soma += loop {
            if let Ok(v) = adc.read_oneshot(pino) {
                break v as u32;
            }
        };
    }
    soma / 64 * DIVISOR_NUM / DIVISOR_DEN
}

/// Medidor nas fitas: LEDs acesos proporcionais à carga, cor pela faixa.
fn mostra_bateria(f: &mut Fitas, mv: u32) {
    let n = if mv <= BAT_VAZIA_MV {
        1
    } else {
        (((mv - BAT_VAZIA_MV) * NUM_LEDS as u32) / (BAT_CHEIA_MV - BAT_VAZIA_MV)).clamp(1, NUM_LEDS as u32) as usize
    };
    let cor = if mv > 6400 {
        (0, 160, 0)
    } else if mv > 6200 {
        (160, 120, 0)
    } else {
        (180, 0, 0)
    };
    f.quadro(|_, i| if i < n { cor } else { APAGADO });
}

#[main]
fn main() -> ! {
    let p = esp_hal::init(esp_hal::Config::default());
    let cfg = OutputConfig::default();
    let mut f = Fitas {
        clk: Output::new(p.GPIO10, Level::Low, cfg),
        data: [
            Output::new(p.GPIO6, Level::Low, cfg),
            Output::new(p.GPIO5, Level::Low, cfg),
            Output::new(p.GPIO7, Level::Low, cfg),
        ],
        delay: Delay::new(),
    };
    let d = Delay::new();

    let mut adc_cfg = AdcConfig::new();
    let mut vbat = adc_cfg.enable_pin_with_cal::<_, AdcCalCurve<ADC1>>(p.GPIO0, Attenuation::_11dB);
    let mut adc = Adc::new(p.ADC1, adc_cfg);

    println!(
        "TESTE-FITAS-C3: CLK=GPIO10, P1=GPIO6, P2=GPIO5, P3=GPIO7, {NUM_LEDS} LEDs/painel, brilho {BRIGHTNESS}/31"
    );
    f.todos(APAGADO);
    d.delay_millis(500);

    let mv = bateria_mv(&mut adc, &mut vbat);
    if mv < BAT_USB_MV {
        println!("BATERIA: {}.{:02} V lido (alimentado pelo USB?), medidor desligado", mv / 1000, mv % 1000 / 10);
    } else {
        println!("BATERIA: {}.{:02} V", mv / 1000, mv % 1000 / 10);
        mostra_bateria(&mut f, mv);
        d.delay_millis(3000);
        f.todos(APAGADO);
        d.delay_millis(300);
    }

    // `--features apagado`: repete o quadro apagado para que uma fita ligada
    // depois também apague (a HD107S guarda o último quadro recebido).
    #[cfg(feature = "apagado")]
    {
        println!("MODO APAGADO: quadros pretos a cada 200 ms");
        loop {
            f.todos(APAGADO);
            d.delay_millis(200);
        }
    }

    // `--features sonda`: níveis estáticos lentos para seguir o sinal com
    // multímetro (C3 0/3,3 V; saídas do U1 e pads da fita 0/5 V).
    #[cfg(feature = "sonda")]
    {
        // CLK e DATA em oposição: distingue CI de DI trocados no pad da fita.
        let mut clk_alto = false;
        loop {
            clk_alto = !clk_alto;
            let (c, dd) = if clk_alto { (Level::High, Level::Low) } else { (Level::Low, Level::High) };
            f.clk.set_level(c);
            for pino in f.data.iter_mut() {
                pino.set_level(dd);
            }
            println!(
                "SONDA: CLK {} / DATA {}",
                if clk_alto { "ALTO" } else { "BAIXO" },
                if clk_alto { "BAIXO" } else { "ALTO" }
            );
            d.delay_millis(4000);
        }
    }

    #[allow(unreachable_code)]
    const ID: [Rgb; 3] = [(255, 0, 0), (0, 255, 0), (0, 0, 255)];

    loop {
        // Bateria baixa: para a sequência e pisca um LED vermelho até desligar.
        let mv = bateria_mv(&mut adc, &mut vbat);
        println!("BATERIA: {}.{:02} V", mv / 1000, mv % 1000 / 10);
        if (BAT_USB_MV..BAT_VAZIA_MV).contains(&mv) {
            println!("BATERIA BAIXA: sequencia parada, recarregar");
            loop {
                f.quadro(|_, i| if i == 0 { (180, 0, 0) } else { APAGADO });
                d.delay_millis(300);
                f.todos(APAGADO);
                d.delay_millis(1700);
                let mv = bateria_mv(&mut adc, &mut vbat);
                println!("BATERIA BAIXA: {}.{:02} V", mv / 1000, mv % 1000 / 10);
            }
        }

        println!("0) IDENTIFICACAO: P1 vermelho, P2 verde, P3 azul");
        for alvo in 0..3 {
            println!("   so P{}", alvo + 1);
            f.quadro(|p, _| if p == alvo { ID[p] } else { APAGADO });
            d.delay_millis(2000);
        }
        println!("   os tres juntos");
        f.quadro(|p, _| ID[p]);
        d.delay_millis(3000);

        println!("1) CONTAGEM cumulativa 1..{NUM_LEDS}");
        for n in 1..=NUM_LEDS {
            f.quadro(|_, i| if i < n { (128, 128, 128) } else { APAGADO });
            d.delay_millis(150);
        }
        d.delay_millis(1000);

        println!("2) MATIZ");
        for h in (0..=255u16).step_by(2) {
            f.quadro(|p, _| matiz((h as u8).wrapping_add(85 * p as u8)));
            d.delay_millis(25);
        }

        println!("3) BRANCO 0..255..0");
        for v in (0..=255u16).step_by(5).chain((0..=255u16).rev().step_by(5)) {
            f.todos((v as u8, v as u8, v as u8));
            d.delay_millis(30);
        }

        println!("APAGADO");
        f.todos(APAGADO);
        d.delay_millis(1000);
    }
}

/// Matiz 0..=255 com saturação e valor plenos.
fn matiz(h: u8) -> Rgb {
    let regiao = h / 43;
    let resto = (h - regiao * 43) * 6;
    match regiao {
        0 => (255, resto, 0),
        1 => (255 - resto, 255, 0),
        2 => (0, 255, resto),
        3 => (0, 255 - resto, 255),
        4 => (resto, 0, 255),
        _ => (255, 0, 255 - resto),
    }
}
