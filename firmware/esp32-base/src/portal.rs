//! Núcleo 0 da ESP32 da base: SoftAP + DHCP + DNS cativo + HTTP + ESP-NOW.
//!
//! Nenhuma rota HTTP tem acesso ao motor (que roda isolado no Núcleo 1).

extern crate alloc;

use alloc::{boxed::Box, vec, vec::Vec};

use esp_hal::{
    peripherals::WIFI,
    time::{Duration, Instant},
};
use esp_println::println;
use esp_radio::{
    esp_now::{BROADCAST_ADDRESS, EspNow, EspNowWifiInterface, PeerInfo},
    wifi::{
        Config as WifiConfig, ControllerConfig, Interface as WifiInterface, PowerSaveMode,
        WifiController, ap::AccessPointConfig,
    },
};
use protocolo_pov::{
    CHUNK_DATA_MAX, CommandPacket, DisplayMode, IMG_BYTES, IMG_TOTAL_CHUNKS, ImgCommitPacket,
    MAX_PACKET_LEN, MAX_TEXT_LEN, Packet, TelemetryPacket, WIFI_CHANNEL, crc32, decode,
    encode_cmd, encode_img_chunk, encode_img_commit,
};
use smoltcp::{
    iface::{Config as IfaceConfig, Interface, PollResult, SocketSet},
    phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken},
    socket::{tcp, udp},
    time::Instant as SmolInstant,
    wire::{EthernetAddress, HardwareAddress, IpAddress, IpCidr, Ipv4Address},
};

const AP_SSID: &str = "HologramOrbiter";
const WEB_PASS: &str = "orbiter2026";
const AP_IP: Ipv4Address = Ipv4Address::new(192, 168, 4, 1);
const INDEX_HTML: &[u8] = include_bytes!("web/index.html");

// ── Adaptador smoltcp::phy::Device para esp_radio::wifi::Interface ──────────

struct ApDevice(WifiInterface);

struct ApRxToken(esp_radio::wifi::WifiRxToken);
struct ApTxToken(esp_radio::wifi::WifiTxToken);

impl RxToken for ApRxToken {
    fn consume<R, F>(self, f: F) -> R
    where
        F: FnOnce(&[u8]) -> R,
    {
        self.0.consume_token(|buf| f(buf))
    }
}

impl TxToken for ApTxToken {
    fn consume<R, F>(self, len: usize, f: F) -> R
    where
        F: FnOnce(&mut [u8]) -> R,
    {
        self.0.consume_token(len, f)
    }
}

impl Device for ApDevice {
    type RxToken<'a> = ApRxToken where Self: 'a;
    type TxToken<'a> = ApTxToken where Self: 'a;

    fn receive(&mut self, _timestamp: SmolInstant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
        self.0.receive().map(|(rx, tx)| (ApRxToken(rx), ApTxToken(tx)))
    }

    fn transmit(&mut self, _timestamp: SmolInstant) -> Option<Self::TxToken<'_>> {
        self.0.transmit().map(ApTxToken)
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut caps = DeviceCapabilities::default();
        // MTU <= 1492 (limite interno do esp-radio) e rajada limitada para não estourar fila TX.
        caps.max_transmission_unit = 1400;
        caps.max_burst_size = Some(2);
        caps.medium = Medium::Ethernet;
        caps
    }
}

// ── Resposta HTTP zero-copy (lê INDEX_HTML direto da flash, sem alocar 7 KB) ─

enum RespBody {
    Static(&'static [u8]),
    Inline([u8; 128], usize),
}

impl RespBody {
    fn as_slice(&self) -> &[u8] {
        match self {
            RespBody::Static(s) => s,
            RespBody::Inline(buf, len) => &buf[..*len],
        }
    }
}

struct HttpResp {
    hdr: [u8; 256],
    hdr_len: usize,
    body: RespBody,
}

impl HttpResp {
    fn new(status: &str, content_type: &str, body: &'static [u8]) -> Self {
        Self::from_body(status, content_type, RespBody::Static(body))
    }

    fn json_inline(buf: [u8; 128], len: usize) -> Self {
        Self::from_body("200 OK", "application/json", RespBody::Inline(buf, len))
    }

    fn from_body(status: &str, content_type: &str, body: RespBody) -> Self {
        let mut hdr = [0u8; 256];
        let mut w = SliceWriter { buf: &mut hdr, pos: 0 };
        use core::fmt::Write;
        let _ = write!(
            w,
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n",
            body.as_slice().len()
        );
        let hdr_len = w.pos;
        Self { hdr, hdr_len, body }
    }

    fn total_len(&self) -> usize {
        self.hdr_len + self.body.as_slice().len()
    }

    /// Fatia restante a partir do offset `off` (primeiro cabeçalho, depois corpo).
    fn slice_from(&self, off: usize) -> &[u8] {
        if off < self.hdr_len {
            &self.hdr[off..self.hdr_len]
        } else {
            let b_off = off - self.hdr_len;
            let body = self.body.as_slice();
            if b_off < body.len() {
                &body[b_off..]
            } else {
                &[]
            }
        }
    }
}

struct SliceWriter<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

impl core::fmt::Write for SliceWriter<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let bytes = s.as_bytes();
        let avail = self.buf.len().saturating_sub(self.pos);
        let n = bytes.len().min(avail);
        self.buf[self.pos..self.pos + n].copy_from_slice(&bytes[..n]);
        self.pos += n;
        Ok(())
    }
}

// ── Estado de conexão HTTP ──────────────────────────────────────────────────

struct HttpConn {
    rx_buf: Vec<u8>,
    resp: Option<HttpResp>,
    tx_off: usize,
    closing: bool,
    last_activity_ms: u64,
    fin_wait2_since_ms: u64,
    last_send_queue: usize,
}

impl HttpConn {
    fn new() -> Self {
        Self {
            rx_buf: Vec::new(),
            resp: None,
            tx_off: 0,
            closing: false,
            last_activity_ms: 0,
            fin_wait2_since_ms: 0,
            last_send_queue: 0,
        }
    }

    fn reset(&mut self) {
        self.rx_buf.clear();
        self.rx_buf.shrink_to(0);
        self.resp = None;
        self.tx_off = 0;
        self.closing = false;
        self.last_activity_ms = 0;
        self.fin_wait2_since_ms = 0;
        self.last_send_queue = 0;
    }
}

// ── Ponto de entrada no Núcleo 0 ────────────────────────────────────────────

pub fn run(wifi_periph: WIFI<'static>) -> ! {

    // Configura buffers Wi-Fi enxutos (mesma configuração validada no PC).
    let ctrl_cfg = ControllerConfig::default()
        .with_rx_queue_size(6)
        .with_tx_queue_size(4)
        .with_static_rx_buf_num(6)
        .with_dynamic_rx_buf_num(16)
        .with_dynamic_tx_buf_num(16)
        .with_rx_ba_win(4);

    let mut wifi = WifiController::new(wifi_periph, ctrl_cfg)
        .expect("falha ao criar WifiController");
    // SoftAP aberto (100% estável no esp-radio); proteção feita por senha no servidor HTTP (WEB_PASS).
    let ap_cfg = AccessPointConfig::default()
        .with_ssid(AP_SSID.try_into().unwrap())
        .with_channel(WIFI_CHANNEL);
    wifi.set_config(&WifiConfig::AccessPoint(ap_cfg))
        .expect("falha ao iniciar SoftAP");
    let _ = wifi.set_power_saving(PowerSaveMode::None);

    // O esp-radio já cria o peer de broadcast na interface Station; removemos e recriamos em AccessPoint.
    let mut esp_now = wifi.esp_now();
    let peer_cfg = PeerInfo {
        interface: EspNowWifiInterface::AccessPoint,
        peer_address: BROADCAST_ADDRESS,
        lmk: None,
        channel: Some(WIFI_CHANNEL),
        encrypt: false,
    };
    let _ = esp_now.remove_peer(&BROADCAST_ADDRESS);
    let peer_res = esp_now.add_peer(peer_cfg);

    let ap_if = WifiInterface::access_point();
    let mac = ap_if.mac_address();
    let mut device = ApDevice(ap_if);

    let mut iface_cfg = IfaceConfig::new(HardwareAddress::Ethernet(EthernetAddress(mac)));
    iface_cfg.random_seed = 0x484F_5242_0001;
    let mut iface = Interface::new(iface_cfg, &mut device, now_smol());
    iface.update_ip_addrs(|addrs| {
        let _ = addrs.push(IpCidr::new(IpAddress::Ipv4(AP_IP), 24));
    });

    let mut sockets = SocketSet::new(vec![]);

    // Socket UDP 67: servidor DHCP mínimo (rede local 192.168.4.0/24, sem gateway/DNS falso)
    let dhcp_rx = udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 4], vec![0u8; 1536]);
    let dhcp_tx = udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 4], vec![0u8; 1536]);
    let mut dhcp_sock = udp::Socket::new(dhcp_rx, dhcp_tx);
    let _ = dhcp_sock.bind(67);
    let dhcp_handle = sockets.add(dhcp_sock);

    // 8 sockets TCP na porta 80 (RX 1024 B / TX 1536 B cada = 20 KB total)
    // Suporta várias sondas paralelas de celulares + PC sem nunca esgotar a porta 80.
    const NUM_HTTP: usize = 8;
    let mut http_handles = Vec::with_capacity(NUM_HTTP);
    let mut conns = Vec::with_capacity(NUM_HTTP);
    for _ in 0..NUM_HTTP {
        let rx = tcp::SocketBuffer::new(vec![0u8; 1024]);
        let tx = tcp::SocketBuffer::new(vec![0u8; 1536]);
        let mut s = tcp::Socket::new(rx, tx);
        let _ = s.listen(80);
        http_handles.push(sockets.add(s));
        conns.push(HttpConn::new());
    }

    let mut seq: u16 = 1;
    let mut frame_id: u16 = 1;
    let mut img_buf: Box<[u8; IMG_BYTES]> = Box::new([0u8; IMG_BYTES]);
    let mut last_telem: Option<(TelemetryPacket, u64)> = None;

    println!(
        "# PORTAL WEB: \"{}\" ch={} ip=192.168.4.1 (senha web=\"{}\") | espnow_peer={:?} | heap_livre={}B",
        AP_SSID,
        WIFI_CHANNEL,
        WEB_PASS,
        peer_res,
        esp_alloc::HEAP.free()
    );

    loop {
        let now_ms = now_ms_safe();

        // Recebe telemetria (RPM/FPS/bateria) enviada pelo ESP32-C3 via ESP-NOW
        for _ in 0..4 {
            let Some(rx) = esp_now.receive() else {
                break;
            };
            if let Some(Packet::Telemetry(t)) = decode(rx.data()) {
                last_telem = Some((t, now_ms));
            }
        }

        // Processa pacotes pendentes no smoltcp (até 4 rodadas por ciclo)
        for _ in 0..4 {
            if iface.poll(now_smol(), &mut device, &mut sockets) == PollResult::None {
                break;
            }
        }

        // 1) DHCP (porta 67)
        handle_dhcp(sockets.get_mut::<udp::Socket>(dhcp_handle));

        // 2) HTTP (porta 80)
        for idx in 0..http_handles.len() {
            let sock = sockets.get_mut::<tcp::Socket>(http_handles[idx]);
            let conn = &mut conns[idx];

            if !sock.is_open() || sock.state() == tcp::State::TimeWait {
                if sock.state() == tcp::State::TimeWait {
                    sock.abort();
                }
                conn.reset();
                let _ = sock.listen(80);
                continue;
            }

            if sock.state() == tcp::State::Listen {
                conn.last_activity_ms = now_ms;
                conn.fin_wait2_since_ms = 0;
                continue;
            }

            // Após entregar tudo e o cliente confirmar o FIN (FinWait2), recicla rápido (1,5 s)
            if sock.state() == tcp::State::FinWait2 && sock.send_queue() == 0 {
                if conn.fin_wait2_since_ms == 0 {
                    conn.fin_wait2_since_ms = now_ms;
                } else if now_ms.saturating_sub(conn.fin_wait2_since_ms) > 1_500 {
                    sock.abort();
                    conn.reset();
                    let _ = sock.listen(80);
                    continue;
                }
            }

            let sq = sock.send_queue();
            if sq != conn.last_send_queue {
                conn.last_send_queue = sq;
                conn.last_activity_ms = now_ms;
            }

            if conn.last_activity_ms == 0 {
                conn.last_activity_ms = now_ms;
            } else if now_ms.saturating_sub(conn.last_activity_ms) > 10_000 {
                println!(
                    "# PORTAL: timeout sock {} state={:?} txq={}",
                    idx,
                    sock.state(),
                    sq
                );
                sock.abort();
                conn.reset();
                continue;
            }

            // Recebe requisição somente se não estamos enviando/fechando
            if sock.can_recv() && conn.resp.is_none() && !conn.closing {
                let mut tmp = [0u8; 512];
                while let Ok(n) = sock.recv_slice(&mut tmp) {
                    if n == 0 {
                        break;
                    }
                    conn.last_activity_ms = now_ms;
                    if conn.rx_buf.len() + n <= 14 * 1024 {
                        conn.rx_buf.extend_from_slice(&tmp[..n]);
                    }
                }

                if let Some(resp) = try_handle_http(
                    &conn.rx_buf,
                    &mut esp_now,
                    &mut seq,
                    &mut frame_id,
                    &mut img_buf,
                    last_telem,
                    now_ms,
                ) {
                    conn.rx_buf.clear();
                    conn.rx_buf.shrink_to(0);
                    conn.resp = Some(resp);
                    conn.tx_off = 0;
                    conn.closing = true;
                    conn.last_activity_ms = now_ms;
                }
            }

            // Envia resposta em fatias sem alocar heap
            if let Some(resp) = &conn.resp {
                while sock.can_send() {
                    let slice = resp.slice_from(conn.tx_off);
                    if slice.is_empty() {
                        break;
                    }
                    match sock.send_slice(slice) {
                        Ok(0) | Err(_) => break,
                        Ok(sent) => {
                            conn.tx_off += sent;
                            conn.last_activity_ms = now_ms;
                        }
                    }
                }
                if conn.tx_off >= resp.total_len() {
                    conn.resp = None;
                    conn.tx_off = 0;
                    // Marca fim da escrita (FinWait1/LastAck): o smoltcp entrega todo o tx_buffer
                    // imediatamente (sem espera de Nagle) e envia FIN logo após o último byte.
                    sock.close();
                }
            } else if !conn.closing
                && sock.state() == tcp::State::CloseWait
                && !sock.can_recv()
                && sock.send_queue() == 0
            {
                // Cliente fechou o lado dele (CloseWait) sem pendências: fecha para liberar o socket.
                sock.close();
                conn.closing = true;
            }
        }

        // Mantém `wifi` vivo e coloca o Núcleo 0 em repouso de hardware (WAITI) por 2 ms,
        // derrubando o consumo/aquecimento da CPU sem prejudicar a latência HTTP/ESP-NOW.
        let _ = &wifi;
        sleep_ms(2);
    }
}

/// Leitura de ms desde o boot protegida contra preempção de ISR no TIMG0::LACT.
#[inline]
fn now_ms_safe() -> u64 {
    critical_section::with(|_| Instant::now().duration_since_epoch().as_millis())
}

/// Dorme o thread do Núcleo 0 (entra no idle_hook WAITI), sem busy-spin.
#[inline]
fn sleep_ms(ms: u64) {
    let deadline = critical_section::with(|_| Instant::now()) + Duration::from_millis(ms);
    esp_rtos::CurrentThreadHandle::get().delay_until(deadline);
}

fn now_smol() -> SmolInstant {
    SmolInstant::from_millis(now_ms_safe() as i64)
}

// ── Processamento HTTP ──────────────────────────────────────────────────────

fn try_handle_http(
    buf: &[u8],
    esp_now: &mut EspNow,
    seq: &mut u16,
    frame_id: &mut u16,
    img_buf: &mut [u8; IMG_BYTES],
    last_telem: Option<(TelemetryPacket, u64)>,
    now_ms: u64,
) -> Option<HttpResp> {
    let hdr_end = buf.windows(4).position(|w| w == b"\r\n\r\n")?;
    let header_str = core::str::from_utf8(&buf[..hdr_end]).ok()?;
    let body = &buf[hdr_end + 4..];

    let mut lines = header_str.lines();
    let req_line = lines.next()?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?;
    let target = parts.next()?;

    let mut content_len: usize = 0;
    let mut host = "";
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("Content-Length") {
                content_len = v.trim().parse().unwrap_or(0);
            } else if k.eq_ignore_ascii_case("Host") {
                host = v.trim();
            }
        }
    }

    if body.len() < content_len {
        return None;
    }

    if method == "POST" && target.starts_with("/api/cmd") {
        let query = target.split_once('?').map(|(_, q)| q).unwrap_or("");
        if !check_web_pass(query) {
            return Some(HttpResp::new("401 Unauthorized", "text/plain", b"Senha incorreta"));
        }
        let cmd = parse_cmd_query(query, *seq);
        *seq = seq.wrapping_add(1);
        let ok = send_cmd_espnow(esp_now, &cmd);
        println!(
            "# PORTAL: cmd modo={:?} brilho={} espnow_ok={}",
            cmd.mode, cmd.brightness, ok
        );
        return Some(HttpResp::new("200 OK", "text/plain", b"OK"));
    }

    if method == "POST" && target.starts_with("/api/image") {
        let query = target.split_once('?').map(|(_, q)| q).unwrap_or("");
        if !check_web_pass(query) {
            return Some(HttpResp::new("401 Unauthorized", "text/plain", b"Senha incorreta"));
        }
        if content_len != IMG_BYTES || body.len() < IMG_BYTES {
            println!(
                "# PORTAL: /api/image tam invalido cl={} body={}",
                content_len,
                body.len()
            );
            return Some(HttpResp::new(
                "400 Bad Request",
                "text/plain",
                b"Expected 10440 bytes",
            ));
        }
        img_buf.copy_from_slice(&body[..IMG_BYTES]);
        let ok = send_image_espnow(esp_now, img_buf, seq, *frame_id);
        println!(
            "# PORTAL: imagem #{} enviada via ESP-NOW (ok={}/99)",
            *frame_id, ok
        );
        *frame_id = frame_id.wrapping_add(1);
        return Some(HttpResp::new("200 OK", "text/plain", b"OK"));
    }

    if method == "GET" && target.starts_with("/api/telemetry") {
        let mut jbuf = [0u8; 128];
        let mut w = SliceWriter {
            buf: &mut jbuf,
            pos: 0,
        };
        use core::fmt::Write;
        if let Some((t, ts)) = last_telem {
            let age = now_ms.saturating_sub(ts);
            if age <= 3_500 {
                let _ = write!(
                    w,
                    "{{\"ok\":true,\"rpm\":{},\"fps\":{},\"bat_mv\":{},\"age_ms\":{}}}",
                    t.rpm, t.fps, t.bat_mv, age
                );
            } else {
                let _ = write!(w, "{{\"ok\":false}}");
            }
        } else {
            let _ = write!(w, "{{\"ok\":false}}");
        }
        let len = w.pos;
        return Some(HttpResp::json_inline(jbuf, len));
    }

    if target == "/favicon.ico" {
        return Some(HttpResp::new("204 No Content", "text/plain", b""));
    }

    if !host.is_empty() && !host.starts_with("192.168.4.1") {
        return Some(HttpResp::new("404 Not Found", "text/plain", b""));
    }

    println!(
        "# PORTAL: HTTP {} {} host={} (heap={}B)",
        method,
        target,
        host,
        esp_alloc::HEAP.free()
    );

    Some(HttpResp::new("200 OK", "text/html; charset=utf-8", INDEX_HTML))
}

fn check_web_pass(query: &str) -> bool {
    for pair in query.split('&') {
        if let Some(("k", v)) = pair.split_once('=') {
            return v == WEB_PASS;
        }
    }
    false
}

fn parse_cmd_query(query: &str, seq: u16) -> CommandPacket {
    let mut mode = DisplayMode::Carousel;
    let mut brightness: u8 = 0;
    let mut r: u8 = 0;
    let mut g: u8 = 0;
    let mut b: u8 = 0;
    let mut text = [b' '; MAX_TEXT_LEN];
    let mut text_len: u8 = 0;

    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        match k {
            "m" => {
                if let Ok(n) = v.parse::<u8>() {
                    if let Some(m) = DisplayMode::from_u8(n) {
                        mode = m;
                    }
                }
            }
            "b" => {
                if let Ok(n) = v.parse::<u8>() {
                    brightness = n.min(31);
                }
            }
            "r" => r = v.parse().unwrap_or(0),
            "g" => g = v.parse().unwrap_or(0),
            "bl" => b = v.parse().unwrap_or(0),
            "t" => {
                text_len = url_decode_ascii(v.as_bytes(), &mut text) as u8;
            }
            _ => {}
        }
    }

    CommandPacket {
        seq,
        mode,
        brightness,
        text_rgb: (r, g, b),
        text_len,
        text,
    }
}

fn url_decode_ascii(src: &[u8], dst: &mut [u8; MAX_TEXT_LEN]) -> usize {
    let mut i = 0;
    let mut o = 0;
    while i < src.len() && o < MAX_TEXT_LEN {
        if src[i] == b'%' && i + 2 < src.len() {
            if let (Some(h), Some(l)) = (hex_val(src[i + 1]), hex_val(src[i + 2])) {
                dst[o] = (h << 4) | l;
                o += 1;
                i += 3;
                continue;
            }
        } else if src[i] == b'+' {
            dst[o] = b' ';
            o += 1;
            i += 1;
            continue;
        }
        dst[o] = src[i];
        o += 1;
        i += 1;
    }
    o
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

// ── Transmissão ESP-NOW (redundante para antena girando) ────────────────────

fn send_cmd_espnow(esp_now: &mut EspNow, cmd: &CommandPacket) -> u8 {
    let mut pkt = [0u8; MAX_PACKET_LEN];
    let n = encode_cmd(cmd, &mut pkt);
    let mut ok = 0u8;
    for _ in 0..3 {
        match esp_now.send(&BROADCAST_ADDRESS, &pkt[..n]) {
            Ok(waiter) => {
                if waiter.wait().is_ok() {
                    ok += 1;
                }
            }
            Err(e) => println!("# PORTAL: esp_now send err={:?}", e),
        }
        sleep_ms(3);
    }
    ok
}

fn send_image_espnow(
    esp_now: &mut EspNow,
    img: &[u8; IMG_BYTES],
    seq: &mut u16,
    frame_id: u16,
) -> u16 {
    let mut pkt = [0u8; MAX_PACKET_LEN];
    let img_crc = crc32(img);
    let mut ok = 0u16;

    // 2 passadas completas dos 48 blocos (~2 ms/bloco → ~190 ms total) para
    // garantir entrega mesmo com a antena do rotor girando a 1800 RPM.
    for _pass in 0..2 {
        for chunk_idx in 0..IMG_TOTAL_CHUNKS {
            let start = chunk_idx * CHUNK_DATA_MAX;
            let end = (start + CHUNK_DATA_MAX).min(IMG_BYTES);
            let n = encode_img_chunk(*seq, frame_id, chunk_idx as u8, &img[start..end], &mut pkt);
            *seq = seq.wrapping_add(1);
            if let Ok(waiter) = esp_now.send(&BROADCAST_ADDRESS, &pkt[..n]) {
                if waiter.wait().is_ok() {
                    ok += 1;
                }
            }
            sleep_ms(2);
        }
    }

    let commit = ImgCommitPacket {
        seq: *seq,
        frame_id,
        img_crc32: img_crc,
    };
    *seq = seq.wrapping_add(1);
    let m = encode_img_commit(&commit, &mut pkt);
    for _ in 0..3 {
        if let Ok(waiter) = esp_now.send(&BROADCAST_ADDRESS, &pkt[..m]) {
            if waiter.wait().is_ok() {
                ok += 1;
            }
        }
        sleep_ms(3);
    }
    ok
}

// ── Servidor DHCP mínimo (UDP 67 → 68) ──────────────────────────────────────

fn handle_dhcp(sock: &mut udp::Socket<'_>) {
    let mut req = [0u8; 576];
    let Ok((n, _meta)) = sock.recv_slice(&mut req) else {
        return;
    };
    if n < 244 || req[0] != 1 || req[236..240] != [99, 130, 83, 99] {
        return;
    }

    let mut msg_type = 0u8;
    let mut i = 240;
    while i + 2 <= n {
        let opt = req[i];
        if opt == 255 {
            break;
        }
        if opt == 0 {
            i += 1;
            continue;
        }
        let len = req[i + 1] as usize;
        if opt == 53 && len == 1 && i + 2 < n {
            msg_type = req[i + 2];
        }
        i += 2 + len;
    }

    let reply_type = match msg_type {
        1 => 2u8, // DHCPOFFER
        3 => 5u8, // DHCPACK
        _ => return,
    };

    let client_octet = 10 + (req[33] % 190);
    let yiaddr = [192, 168, 4, client_octet];

    let mut resp = [0u8; 300];
    resp[0] = 2; // BOOTREPLY
    resp[1] = 1; // Ethernet
    resp[2] = 6; // MAC len
    resp[4..8].copy_from_slice(&req[4..8]); // xid
    resp[10..12].copy_from_slice(&req[10..12]); // flags
    resp[16..20].copy_from_slice(&yiaddr); // yiaddr
    resp[20..24].copy_from_slice(&AP_IP.octets()); // siaddr
    resp[28..44].copy_from_slice(&req[28..44]); // chaddr
    resp[236..240].copy_from_slice(&[99, 130, 83, 99]); // magic cookie

    // IP + máscara + router 192.168.4.1 (sem DNS falso → zero spam de sondas de internet!)
    let opts: &[u8] = &[
        53, 1, reply_type,
        54, 4, 192, 168, 4, 1,
        51, 4, 0, 0, 14, 16,
        1, 4, 255, 255, 255, 0,
        3, 4, 192, 168, 4, 1,
        255,
    ];
    resp[240..240 + opts.len()].copy_from_slice(opts);

    let _ = sock.send_slice(
        &resp[..300],
        (IpAddress::Ipv4(Ipv4Address::BROADCAST), 68),
    );
    println!("# PORTAL: DHCP tipo {} -> 192.168.4.{}", reply_type, client_octet);
}
