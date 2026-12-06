//! ESP32 da base: gerador do sinal do ESC (esquema 05 §8).
//!
//! | Sinal           | Pino | Ligação                                          |
//! |-----------------|------|--------------------------------------------------|
//! | Sinal do ESC    | D25  | pull-down de 10 kΩ ao GND                         |
//! | Partida         | D32  | botão ao GND, pull-up interno                     |
//! | Parada          | D33  | botão ao GND, pull-up interno                     |
//! | Serial          | USB  | 115200 8N1: registro e teclas (`h` mostra a ajuda) |
//!
//! A lógica fica em `controle-motor` e é testada no Mac; aqui só há a ligação
//! com o LEDC, os botões, a serial e o watchdog.
#![no_std]
#![no_main]
#![deny(
    clippy::mem_forget,
    reason = "mem::forget is generally not safe to do with esp_hal types, especially those \
    holding buffers for the duration of a data transfer."
)]

mod portal;

use core::fmt;

use controle_motor::{
    button::{Panel, Request},
    config,
    console::{self, Action, Console},
    controller::{Command, Controller, Event, Reply, StartMode, StopSource},
    pwm,
};
use esp_hal::{
    clock::CpuClock,
    gpio::{DriveMode, Input, InputConfig, Pull},
    ledc::{
        LSGlobalClkSource, Ledc, LowSpeed,
        channel::{self, ChannelHW, ChannelIFace},
        timer::{self, TimerIFace},
    },
    main,
    peripherals::{GPIO, GPIO1, GPIO3, GPIO25, GPIO32, GPIO33, IO_MUX, LEDC, RTC_IO, RTC_TIMER, TIMG0, UART0},
    ram,
    rtc_cntl::{Rtc, RwdtStage, SocResetReason},
    system::Stack,
    time::{Duration, Rate},
    timer::{
        Timer as HalTimer,
        timg::{MwdtStage, TimerGroup},
    },
    uart::{self, Uart},
};
use esp_println::{print, println};
use static_cell::ConstStaticCell;

static APP_CORE_STACK: ConstStaticCell<Stack<8192>> = ConstStaticCell::new(Stack::new());

struct MotorPeripherals {
    timg0: TIMG0<'static>,
    rtc_timer: RTC_TIMER<'static>,
    ledc: LEDC<'static>,
    gpio25: GPIO25<'static>,
    gpio32: GPIO32<'static>,
    gpio33: GPIO33<'static>,
    uart0: UART0<'static>,
    gpio3: GPIO3<'static>,
    gpio1: GPIO1<'static>,
}

esp_bootloader_esp_idf::esp_app_desc!();

/// Duty inicial do canal, em %: o pulso de parada logo na configuração,
/// antes do valor exato.
const STOP_DUTY_PCT: u8 = (config::STOP_US as u32 * config::PWM_FREQ_HZ / 10_000) as u8;

/// Bytes da serial tratados por volta do laço de 1 ms.
const SERIAL_BYTES_PER_PASS: usize = 4;

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    // Reinício completo: o LEDC volta ao reset, o D25 cai no pull-down e o ESC
    // perde o sinal. No boot seguinte vale o REINÍCIO: 1000 µs e espera.
    println!("\n# PÂNICO: {info}");
    // Breve espera (~10 ms a 80 MHz) para a UART0 esvaziar a mensagem antes do reset.
    esp_hal::xtensa_lx::timer::delay(800_000);
    esp_hal::system::software_reset()
}

#[main]
fn main() -> ! {
    // 80 MHz (mínimo do Wi-Fi no ESP32, mantendo APB em 80 MHz) reduz drasticamente o calor da placa.
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::_80MHz));

    // Heap para Wi-Fi SoftAP + smoltcp + buffer de imagem (10,4 KB).
    esp_alloc::heap_allocator!(#[ram(reclaimed)] size: 64 * 1024);
    esp_alloc::heap_allocator!(size: 72 * 1024);

    // Escalonador no TIMG1 (mantém TIMG0 livre e dedicado ao watchdog do motor).
    let timg1 = TimerGroup::new(peripherals.TIMG1);
    esp_rtos::start(timg1.timer0, peripherals.FROM_CPU_INTR0);

    // Núcleo 1 (APP_CPU): controle do motor ESC 100% isolado do Wi-Fi/HTTP.
    let motor_p = MotorPeripherals {
        timg0: peripherals.TIMG0,
        rtc_timer: peripherals.RTC_TIMER,
        ledc: peripherals.LEDC,
        gpio25: peripherals.GPIO25,
        gpio32: peripherals.GPIO32,
        gpio33: peripherals.GPIO33,
        uart0: peripherals.UART0,
        gpio3: peripherals.GPIO3,
        gpio1: peripherals.GPIO1,
    };
    esp_rtos::start_second_core(
        peripherals.CPU_CTRL,
        peripherals.FROM_CPU_INTR1,
        APP_CORE_STACK.take(),
        move || motor_core_main(motor_p),
    );

    // Núcleo 0 (PRO_CPU): SoftAP + portal web + envio ESP-NOW (sem acesso ao motor).
    portal::run(peripherals.WIFI)
}

fn motor_core_main(peripherals: MotorPeripherals) -> ! {
    // WATCHDOG primeiro: daqui em diante, travar é reiniciar. São dois,
    // independentes: o do grupo de timers (clock do APB) e o do RTC
    // (oscilador lento). Os dois reiniciam o chip inteiro, LEDC incluído.
    let timg0 = TimerGroup::new(peripherals.timg0);
    let mut tg_wdt = timg0.wdt;
    tg_wdt.set_timeout(
        MwdtStage::Stage0,
        Duration::from_millis(config::WATCHDOG_MS),
    );
    tg_wdt.enable();
    // Relógio privativo do Núcleo 1 (TIMG0_T0): nunca toca no TIMG0::LACT
    // compartilhado com o Núcleo 0 / Wi-Fi (elimina corrida dual-core na virada de 4m28s).
    let core1_timer = timg0.timer0;
    core1_timer.enable_interrupt(false);
    core1_timer.enable_auto_reload(false);
    core1_timer.start();
    let now_us = || core1_timer.now().duration_since_epoch().as_micros();
    let now_ms = || (now_us() / 1_000) as u32;
    let mut rtc = Rtc::new(peripherals.rtc_timer);
    rtc.rwdt.set_timeout(
        RwdtStage::Stage0,
        Duration::from_millis(config::WATCHDOG_MS),
    );
    rtc.rwdt.enable();

    // Sinal do ESC: 50 Hz, 16 bits, já no pulso de parada.
    let mut ledc = Ledc::new(peripherals.ledc);
    ledc.set_global_slow_clock(LSGlobalClkSource::APBClk);
    let mut pwm_timer = ledc.timer::<LowSpeed>(timer::Number::Timer0);
    pwm_timer
        .configure(timer::config::Config {
            duty: timer::config::Duty::Duty16Bit,
            clock_source: timer::LSClockSource::APBClk,
            frequency: Rate::from_hz(config::PWM_FREQ_HZ),
        })
        .unwrap();
    let mut esc = ledc.channel(channel::Number::Channel0, peripherals.gpio25);
    esc.configure(channel::config::Config {
        timer: &pwm_timer,
        duty_pct: STOP_DUTY_PCT,
        drive_mode: DriveMode::PushPull,
    })
    .unwrap();

    let lim = config::LIMITS;
    let mut duty = pwm::duty_for(lim.stop_ns(), &lim, config::PWM_FREQ_HZ, config::PWM_BITS);
    esc.set_duty_hw(duty);

    // Habilita leitura de retorno (FUN_IE=1) e força máxima de saída (40 mA, FUN_DRV=3) no GPIO25.
    IO_MUX::regs()
        .gpio25()
        .modify(|_, w| unsafe { w.fun_ie().set_bit().fun_drv().bits(3) });
    let golden_regs = D25Regs::read();
    let mut d25_mon = D25Monitor::new(now_us(), golden_regs);
    let mut steady_since_ms = now_ms();

    let start_button = Input::new(
        peripherals.gpio32,
        InputConfig::default().with_pull(Pull::Up),
    );
    let stop_button = Input::new(
        peripherals.gpio33,
        InputConfig::default().with_pull(Pull::Up),
    );

    let mut serial = Uart::new(peripherals.uart0, uart::Config::default())
        .unwrap()
        .with_rx(peripherals.gpio3)
        .with_tx(peripherals.gpio1);

    banner();

    let t0 = now_ms();
    let mut ctl = Controller::new(
        lim,
        config::INITIAL_TARGET_US,
        config::INITIAL_RAMP_MS,
        config::INITIAL_KICK_MS,
        t0,
    );
    let mut panel = Panel::new(config::START_DEBOUNCE_MS, config::STOP_DEBOUNCE_MS, t0);
    let mut console = Console::new(config::NUDGE_COARSE_US, config::NUDGE_FINE_US);
    let mut next_log = t0;
    let mut logged_state = ctl.state();
    let mut tick_us = now_us();

    loop {
        tg_wdt.feed();
        rtc.rwdt.feed();
        let now = now_ms();

        if let Some(request) = panel.update(start_button.is_low(), stop_button.is_low(), now) {
            let command = match request {
                Request::Start => Command::Start,
                Request::Stop => Command::Stop(StopSource::Button),
            };
            handle(
                Action::Command(command),
                &mut ctl,
                &panel,
                stop_button.is_low(),
                now,
            );
        }

        // Poucos bytes por volta: cada resposta trava na impressão, e uma
        // colagem longa não pode segurar o laço até o watchdog.
        let mut byte = [0u8];
        for _ in 0..SERIAL_BYTES_PER_PASS {
            if !serial.read_ready() {
                break;
            }
            // Erro de recepção (ruído, estouro): o byte é descartado.
            if !matches!(serial.read_buffered(&mut byte), Ok(1)) {
                continue;
            }
            let was_editing = console.is_editing();
            let action = console.feed(byte[0], now);
            if was_editing && !console.is_editing() {
                println!();
            }
            if let Some(action) = action {
                handle(action, &mut ctl, &panel, stop_button.is_low(), now);
            }
        }
        if let Some(action) = console.poll(now) {
            println!();
            handle(action, &mut ctl, &panel, stop_button.is_low(), now);
        }

        match ctl.update(now) {
            Some(Event::Armed) => println!(
                "# armado: {} µs por {} s; partida por g ou botão D32",
                lim.stop_us,
                lim.arming_ms / 1000
            ),
            Some(Event::KickReached { after_ms }) => println!(
                "# CHUTE em {} µs após {} s de subida; dura {} s (k encerra antes)",
                lim.kick_us,
                Tenths(after_ms / 100),
                Tenths(ctl.kick_ms() / 100)
            ),
            Some(Event::KickEnded { held_ms }) => println!(
                "# fim do chute após {} s: descendo a {} µs",
                Tenths(held_ms / 100),
                ctl.target_us()
            ),
            Some(Event::Reached {
                target_us,
                after_ms,
            }) => println!(
                "# REGIME em {target_us} µs: {} s de movimento, {} s desde a partida",
                Tenths(after_ms / 100),
                Tenths(ctl.running_ms(now).unwrap_or(0) / 100)
            ),
            Some(Event::SoftStopped { run_ms }) => println!(
                "# PARADO (parada suave) após {} s de giro",
                Tenths(run_ms / 100)
            ),
            None => {}
        }

        // Fora da configuração, o LEDC só é escrito aqui, sempre por `duty_for`,
        // que prende o pulso no chute.
        let wanted = pwm::duty_for(ctl.pulse_ns(), &lim, config::PWM_FREQ_HZ, config::PWM_BITS);
        if wanted != duty {
            duty = wanted;
            esc.set_duty_hw(duty);
            steady_since_ms = now;
        }

        // Monitor elétrico em tempo real do D25 + registradores LEDC/GPIO25/RTC_IO (1×/s)
        d25_mon.check_periodic(
            now,
            now_us(),
            duty,
            ctl.pulse_ns() / 1_000,
            ctl.state().is_running(),
            now.wrapping_sub(steady_since_ms) > 1_200,
        );

        // Registro no período, e já na volta em que o estado muda.
        let due = now.wrapping_sub(next_log) as i32 >= 0 || ctl.state() != logged_state;
        if due && !console.is_editing() {
            log_line(&ctl, duty, now);
            logged_state = ctl.state();
            next_log = now.wrapping_add(if ctl.state().is_running() {
                config::LOG_RUNNING_MS
            } else {
                config::LOG_IDLE_MS
            });
        }

        while now_us().wrapping_sub(tick_us) < 1_000 {
            d25_mon.sample(now_us());
        }
        tick_us = now_us();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct D25Regs {
    ledc_ch_conf0: u32,
    ledc_tm_conf: u32,
    gpio25_out: u32,
    io_mux25: u32,
    rtcio_dac1: u32,
}

impl D25Regs {
    #[inline]
    fn read() -> Self {
        let ledc = LEDC::regs();
        Self {
            // Mascara bits para_up (auto-limpantes ao atualizar duty/timer)
            ledc_ch_conf0: ledc.lsch(0).conf0().read().bits() & !(1 << 4),
            ledc_tm_conf: ledc.lstimer(0).conf().read().bits() & !(1 << 25),
            gpio25_out: GPIO::regs().func_out_sel_cfg(25).read().bits(),
            io_mux25: IO_MUX::regs().gpio25().read().bits(),
            rtcio_dac1: RTC_IO::regs().pad_dac1().read().bits(),
        }
    }
}

struct D25Monitor {
    golden: D25Regs,
    last_regs: D25Regs,
    prev_hi: bool,
    has_rise: bool,
    in_pulse: bool,
    last_rise_us: u64,
    pulses: u32,
    min_pw: u32,
    max_pw: u32,
    min_per: u32,
    max_per: u32,
    last_check_ms: u32,
    sec_count: u32,
}

impl D25Monitor {
    fn new(now_us: u64, golden: D25Regs) -> Self {
        let pin_hi = (GPIO::regs().in_().read().bits() & (1 << 25)) != 0;
        Self {
            golden,
            last_regs: golden,
            prev_hi: pin_hi,
            has_rise: false,
            in_pulse: false,
            last_rise_us: now_us,
            pulses: 0,
            min_pw: u32::MAX,
            max_pw: 0,
            min_per: u32::MAX,
            max_per: 0,
            last_check_ms: (now_us / 1_000) as u32,
            sec_count: 0,
        }
    }

    #[inline]
    fn sample(&mut self, t_us: u64) {
        let hi = (GPIO::regs().in_().read().bits() & (1 << 25)) != 0;
        if hi != self.prev_hi {
            if hi {
                if self.has_rise {
                    let per = t_us.wrapping_sub(self.last_rise_us) as u32;
                    if per < self.min_per {
                        self.min_per = per;
                    }
                    if per > self.max_per {
                        self.max_per = per;
                    }
                }
                self.last_rise_us = t_us;
                self.has_rise = true;
                self.in_pulse = true;
            } else if self.in_pulse {
                let pw = t_us.wrapping_sub(self.last_rise_us) as u32;
                if pw < self.min_pw {
                    self.min_pw = pw;
                }
                if pw > self.max_pw {
                    self.max_pw = pw;
                }
                self.pulses += 1;
                self.in_pulse = false;
            }
            self.prev_hi = hi;
        }
    }

    fn check_periodic(
        &mut self,
        now_ms: u32,
        now_us: u64,
        expected_duty: u32,
        expected_us: u32,
        is_running: bool,
        steady: bool,
    ) {
        let regs = D25Regs::read();
        if regs != self.last_regs {
            println!(
                "# ALERTA D25 REGS! ch={:#x}->{:#x} tm={:#x}->{:#x} out={:#x}->{:#x} mux={:#x}->{:#x} dac1={:#x}->{:#x}",
                self.golden.ledc_ch_conf0,
                regs.ledc_ch_conf0,
                self.golden.ledc_tm_conf,
                regs.ledc_tm_conf,
                self.golden.gpio25_out,
                regs.gpio25_out,
                self.golden.io_mux25,
                regs.io_mux25,
                self.golden.rtcio_dac1,
                regs.rtcio_dac1,
            );
            self.last_regs = regs;
        }

        if now_ms.wrapping_sub(self.last_check_ms) < 1_000 {
            return;
        }
        self.last_check_ms = now_ms;
        self.sec_count = self.sec_count.wrapping_add(1);

        let duty_r = LEDC::regs().lsch(0).duty_r().read().bits() >> 4;
        let since_rise_ms = if self.has_rise {
            now_us.wrapping_sub(self.last_rise_us) / 1_000
        } else {
            9999
        };
        let min_pw = if self.pulses > 0 { self.min_pw } else { 0 };
        let min_per = if self.min_per != u32::MAX { self.min_per } else { 0 };

        let duty_bad = steady && duty_r != expected_duty;
        let pulse_bad = self.sec_count >= 2
            && (self.pulses < 47
                || self.max_per > 22_000
                || since_rise_ms > 50
                || (steady
                    && (min_pw + 120 < expected_us || self.max_pw > expected_us + 120)));

        if duty_bad || pulse_bad {
            println!(
                "# ALERTA D25 PWM! pulsos={}/s pw={}..{}us (esp={}us) per={}..{}us duty_r={}/{} sem_borda={}ms",
                self.pulses,
                min_pw,
                self.max_pw,
                expected_us,
                min_per,
                self.max_per,
                duty_r,
                expected_duty,
                since_rise_ms
            );
        } else if self.sec_count == 2 || (is_running && self.sec_count % 10 == 0) {
            println!(
                "# D25 OK: {}/s pw={}..{}us per={}..{}us duty_r={}/{}",
                self.pulses,
                min_pw,
                self.max_pw,
                min_per,
                self.max_per,
                duty_r,
                expected_duty
            );
        }

        self.pulses = 0;
        self.min_pw = u32::MAX;
        self.max_pw = 0;
        self.min_per = u32::MAX;
        self.max_per = 0;
    }
}

fn banner() {
    println!();
    println!(
        "# ESP32 da base: gerador do ESC, {}",
        env!("CARGO_PKG_VERSION")
    );
    let reason = esp_hal::system::reset_reason();
    println!("# reinício: {reason:?}");
    if matches!(
        reason,
        Some(
            SocResetReason::CoreSw
                | SocResetReason::Cpu0Sw
                | SocResetReason::CoreMwdt0
                | SocResetReason::CoreMwdt1
                | SocResetReason::CpuMwdt0
                | SocResetReason::CoreRtcWdt
                | SocResetReason::Cpu0RtcWdt
                | SocResetReason::SysRtcWdt
                | SocResetReason::SysBrownOut
        )
    ) {
        println!("# ATENÇÃO: reinício por pânico, watchdog ou queda de tensão; ver acima");
    }
    let lim = config::LIMITS;
    println!(
        "# ESC: PPM {}–{} µs · parada {} µs · {} Hz",
        lim.ppm_min_us,
        lim.ppm_max_us,
        lim.stop_us,
        config::PWM_FREQ_HZ
    );
    println!(
        "# faixa de alvos {}–{} µs",
        lim.target_min_us, lim.ceiling_us
    );
    println!(
        "# teto de regime {} µs{} · watchdog {} ms",
        lim.ceiling_us,
        if config::CEILING_MEASURED {
            ""
        } else {
            " (ESTIMADO, não medido com tacômetro)"
        },
        config::WATCHDOG_MS
    );
    println!(
        "# partida padrão: linear até o alvo em {} s; l/o selecionam linear/overshoot",
        Tenths(config::INITIAL_RAMP_MS / 100)
    );
    println!(
        "# overshoot opcional: subida de {} s ao chute de {} µs, chute de {} s, descida a {} µs/s",
        Tenths(config::INITIAL_RAMP_MS / 100),
        lim.kick_us,
        Tenths(config::INITIAL_KICK_MS / 100),
        lim.fall_rate_ns_per_s() / 1000
    );
    println!(
        "# ajustes em giro e parada suave (d) a {} µs/s; espaço, p e D33 param na hora",
        lim.adjust_rate_ns_per_s() / 1000
    );
    println!(
        "# armando: {} µs por {} s",
        lim.stop_us,
        lim.arming_ms / 1000
    );
    println!("{}", console::HELP);
    println!("# D;t_ms;estado;pulso_us;acel_%;alvo_us;giro_s");
}

/// Aplica um comando e conta o que aconteceu.
fn apply(ctl: &mut Controller, command: Command, now: u32) {
    let pulse_before = ctl.pulse_ns();
    let running_before = ctl.running_ms(now);
    match ctl.command(command, now) {
        Reply::Started { count } => match ctl.start_mode() {
            StartMode::Linear => println!(
                "# PARTIDA {count} linear: de {} ao alvo {} µs em {} s",
                ctl.limits().ppm_min_us,
                ctl.target_us(),
                Tenths(ctl.ramp_ms() / 100)
            ),
            StartMode::Overshoot => println!(
                "# PARTIDA {count} overshoot: de {} a {} µs (chute) em {} s, chute de {} s, depois {} µs",
                ctl.limits().ppm_min_us,
                ctl.limits().kick_us,
                Tenths(ctl.ramp_ms() / 100),
                Tenths(ctl.kick_ms() / 100),
                ctl.target_us()
            ),
        },
        Reply::StartMode { mode } => println!("# perfil de partida: {}", mode.label()),
        Reply::Stopped { was_running } => {
            let Command::Stop(source) = command else {
                return;
            };
            match (was_running, running_before) {
                (true, Some(run_ms)) => println!(
                    "# PARADO {} em {} µs, após {} s de giro",
                    source.label(),
                    Tenths((pulse_before + 50) / 100),
                    Tenths(run_ms / 100)
                ),
                _ if source == StopSource::Serial => println!("# já parado"),
                _ => {}
            }
        }
        Reply::Target {
            target_us,
            saturated,
        } => println!(
            "# alvo {target_us} µs{}",
            if saturated { " (no limite)" } else { "" }
        ),
        Reply::SoftStop { was_running: true } => println!(
            "# PARADA SUAVE em {} µs: descendo ao acelerador zero a {} µs/s",
            Tenths((pulse_before + 50) / 100),
            ctl.limits().adjust_rate_ns_per_s() / 1000
        ),
        Reply::SoftStop { was_running: false } => println!("# já parado"),
        Reply::KickEnded => println!(
            "# chute encerrado pela tecla em {} µs: descendo a {} µs",
            Tenths((pulse_before + 50) / 100),
            ctl.target_us()
        ),
        Reply::Ramp { ramp_ms } => println!("# subida até o alvo/chute: {} s", ramp_ms / 1000),
        Reply::Kick { kick_ms } => println!("# chute: {} s", kick_ms / 1000),
        Reply::Rejected(reject) => println!("# recusado: {}", reject.message()),
    }
}

fn handle(action: Action, ctl: &mut Controller, panel: &Panel, stop_raw: bool, now: u32) {
    match action {
        Action::Command(Command::Start) if !panel.allows_start(stop_raw) => {
            println!("# recusado: botão de parada pressionado; solte antes de dar partida");
        }
        Action::Command(command) => apply(ctl, command, now),
        Action::Echo(0x08) => print!("\x08 \x08"),
        Action::Echo(byte) => print!("{}", byte as char),
        Action::Status => status(ctl, panel),
        Action::Help => println!("{}", console::HELP),
        Action::Error(why) => println!("# {why}"),
        Action::Freeze => {
            println!(
                "# ensaio do WATCHDOG: laço travado; reinício em {} ms",
                config::WATCHDOG_MS
            );
            #[allow(clippy::empty_loop)]
            loop {}
        }
    }
}

fn status(ctl: &Controller, panel: &Panel) {
    let lim = ctl.limits();
    let pressed = |p: bool| if p { "pressionado" } else { "solto" };
    println!(
        "# {} · perfil {} · pulso {} µs · alvo {} µs · subida {} s · chute (só overshoot) {} µs por {} s · teto {} µs{} · partidas {}",
        ctl.state().label(),
        ctl.start_mode().label(),
        Tenths((ctl.pulse_ns() + 50) / 100),
        ctl.target_us(),
        ctl.ramp_ms() / 1000,
        lim.kick_us,
        ctl.kick_ms() / 1000,
        lim.ceiling_us,
        if config::CEILING_MEASURED {
            ""
        } else {
            " (estimado)"
        },
        ctl.starts()
    );
    println!(
        "# botões: partida {}, parada {}",
        pressed(panel.start_pressed()),
        pressed(panel.stop_pressed())
    );
}

/// Linha de registro: separador `;` e vírgula decimal, como no resto do projeto.
fn log_line(ctl: &Controller, duty: u32, now: u32) {
    let pulse_ns = pwm::pulse_ns_for(duty, config::PWM_FREQ_HZ, config::PWM_BITS);
    print!(
        "D;{now};{};{};{};{};",
        ctl.state().label(),
        Tenths((pulse_ns + 50) / 100),
        Tenths(ctl.throttle_permille()),
        ctl.target_us()
    );
    match ctl.running_ms(now) {
        Some(ms) => println!("{}", Tenths(ms / 100)),
        None => println!(),
    }
}

/// Valor em décimos, impresso com vírgula: `Tenths(12345)` → `1234,5`.
struct Tenths(u32);

impl fmt::Display for Tenths {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{},{}", self.0 / 10, self.0 % 10)
    }
}
