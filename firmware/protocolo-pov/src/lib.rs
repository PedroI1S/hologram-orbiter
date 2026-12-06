//! Protocolo ESP-NOW do Hologram Orbiter v4.0 (`no_std`).
//!
//! Todos os pacotes têm:
//! - Cabeçalho de 6 bytes: `[b'H', b'O', VERSION, kind, seq_lo, seq_hi]`
//! - Corpo variável
//! - Rodapé de 4 bytes: `crc32` (IEEE 802.3, little-endian) sobre cabeçalho + corpo.
//!
//! Tamanho máximo de pacote: 236 bytes (≤ 250 bytes do ESP-NOW v1).

#![cfg_attr(not(test), no_std)]

/// Canal Wi-Fi travado entre o SoftAP da base e o ESP-NOW do rotor.
pub const WIFI_CHANNEL: u8 = 1;

/// Dimensões do cilindro de imagem.
pub const IMG_COLS: usize = 180;
pub const IMG_LEDS: usize = 29;
pub const IMG_PIXELS: usize = IMG_COLS * IMG_LEDS; // 5 220 pixels
pub const IMG_BYTES: usize = IMG_PIXELS * 2; // 10 440 bytes (RGB565 LE)

/// Tamanho útil de cada bloco de imagem enviado por ESP-NOW.
pub const CHUNK_DATA_MAX: usize = 220;

/// Total de blocos para uma imagem completa: ceil(10440 / 220) = 48.
pub const IMG_TOTAL_CHUNKS: usize = IMG_BYTES.div_ceil(CHUNK_DATA_MAX);

/// Tamanho máximo do texto ao vivo (ASCII).
pub const MAX_TEXT_LEN: usize = 32;

/// Tamanho máximo de um pacote ESP-NOW serializado por este protocolo.
pub const MAX_PACKET_LEN: usize = 240;

const MAGIC: [u8; 2] = *b"HO";
const VERSION: u8 = 1;

const KIND_CMD: u8 = 1;
const KIND_IMG_CHUNK: u8 = 2;
const KIND_IMG_COMMIT: u8 = 3;
const KIND_TELEMETRY: u8 = 4;

/// Modo de exibição comandado ao rotor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DisplayMode {
    Carousel = 0,
    Calibracao = 1,
    Texto = 2,
    Globo = 3,
    Helice = 4,
    Vortice = 5,
    CustomImage = 6,
    Telemetria = 7,
}

impl DisplayMode {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Carousel),
            1 => Some(Self::Calibracao),
            2 => Some(Self::Texto),
            3 => Some(Self::Globo),
            4 => Some(Self::Helice),
            5 => Some(Self::Vortice),
            6 => Some(Self::CustomImage),
            7 => Some(Self::Telemetria),
            _ => None,
        }
    }
}

/// Comando leve (cabe em 1 único pacote ESP-NOW).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandPacket {
    pub seq: u16,
    pub mode: DisplayMode,
    /// Brilho global APA102/HD107S (1..=31). 0 = manter atual.
    pub brightness: u8,
    /// Cor do texto: `(0, 0, 0)` = modo arco-íris automático.
    pub text_rgb: (u8, u8, u8),
    /// Se `text_len > 0`, substitui o texto exibido na cena Texto.
    pub text_len: u8,
    pub text: [u8; MAX_TEXT_LEN],
}

/// Bloco de imagem RGB565 (`chunk_idx` em `0..48`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImgChunkPacket<'a> {
    pub seq: u16,
    pub frame_id: u16,
    pub chunk_idx: u8,
    pub data: &'a [u8],
}

/// Confirmação de fim de imagem com CRC-32 do buffer inteiro (`IMG_BYTES`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImgCommitPacket {
    pub seq: u16,
    pub frame_id: u16,
    pub img_crc32: u32,
}

/// Telemetria enviada periodicamente do rotor (C3) para a base (ESP32).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TelemetryPacket {
    pub seq: u16,
    pub rpm: u16,
    /// Taxa efetiva de quadros/passagens (3 painéis → `rpm * 3 / 60 = rpm / 20`).
    pub fps: u16,
    pub bat_mv: u16,
    pub mode: u8,
}

/// Pacote decodificado e validado por CRC-32.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packet<'a> {
    Cmd(CommandPacket),
    ImgChunk(ImgChunkPacket<'a>),
    ImgCommit(ImgCommitPacket),
    Telemetry(TelemetryPacket),
}

/// CRC-32 (IEEE 802.3, polinômio 0xEDB88320) sem tabela grande (compacto e rápido).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Converte pixel RGB565 (little-endian `u16`) em `(r, g, b)` 8-bit.
#[inline(always)]
pub const fn rgb565_to_rgb888(px: u16) -> (u8, u8, u8) {
    let r5 = ((px >> 11) & 0x1F) as u8;
    let g6 = ((px >> 5) & 0x3F) as u8;
    let b5 = (px & 0x1F) as u8;
    ((r5 << 3) | (r5 >> 2), (g6 << 2) | (g6 >> 4), (b5 << 3) | (b5 >> 2))
}

/// Converte `(r, g, b)` 8-bit em RGB565 (`u16`).
#[inline(always)]
pub const fn rgb888_to_rgb565(r: u8, g: u8, b: u8) -> u16 {
    (((r as u16) & 0xF8) << 8) | (((g as u16) & 0xFC) << 3) | ((b as u16) >> 3)
}

/// Serializa um `CommandPacket` em `out` e retorna o número de bytes escritos.
pub fn encode_cmd(cmd: &CommandPacket, out: &mut [u8; MAX_PACKET_LEN]) -> usize {
    let text_len = (cmd.text_len as usize).min(MAX_TEXT_LEN);
    out[0..2].copy_from_slice(&MAGIC);
    out[2] = VERSION;
    out[3] = KIND_CMD;
    out[4..6].copy_from_slice(&cmd.seq.to_le_bytes());
    out[6] = cmd.mode as u8;
    out[7] = cmd.brightness.min(31);
    out[8] = cmd.text_rgb.0;
    out[9] = cmd.text_rgb.1;
    out[10] = cmd.text_rgb.2;
    out[11] = text_len as u8;
    out[12..12 + text_len].copy_from_slice(&cmd.text[..text_len]);
    let body_end = 12 + text_len;
    let crc = crc32(&out[..body_end]);
    out[body_end..body_end + 4].copy_from_slice(&crc.to_le_bytes());
    body_end + 4
}

/// Serializa um bloco de imagem (`chunk_idx` em `0..IMG_TOTAL_CHUNKS`) em `out`.
pub fn encode_img_chunk(
    seq: u16,
    frame_id: u16,
    chunk_idx: u8,
    data: &[u8],
    out: &mut [u8; MAX_PACKET_LEN],
) -> usize {
    let len = data.len().min(CHUNK_DATA_MAX);
    out[0..2].copy_from_slice(&MAGIC);
    out[2] = VERSION;
    out[3] = KIND_IMG_CHUNK;
    out[4..6].copy_from_slice(&seq.to_le_bytes());
    out[6..8].copy_from_slice(&frame_id.to_le_bytes());
    out[8] = chunk_idx;
    out[9] = len as u8;
    out[10..10 + len].copy_from_slice(&data[..len]);
    let body_end = 10 + len;
    let crc = crc32(&out[..body_end]);
    out[body_end..body_end + 4].copy_from_slice(&crc.to_le_bytes());
    body_end + 4
}

/// Serializa um `ImgCommitPacket` em `out`.
pub fn encode_img_commit(commit: &ImgCommitPacket, out: &mut [u8; MAX_PACKET_LEN]) -> usize {
    out[0..2].copy_from_slice(&MAGIC);
    out[2] = VERSION;
    out[3] = KIND_IMG_COMMIT;
    out[4..6].copy_from_slice(&commit.seq.to_le_bytes());
    out[6..8].copy_from_slice(&commit.frame_id.to_le_bytes());
    out[8..12].copy_from_slice(&commit.img_crc32.to_le_bytes());
    let crc = crc32(&out[..12]);
    out[12..16].copy_from_slice(&crc.to_le_bytes());
    16
}

/// Serializa um `TelemetryPacket` em `out`.
pub fn encode_telemetry(t: &TelemetryPacket, out: &mut [u8; MAX_PACKET_LEN]) -> usize {
    out[0..2].copy_from_slice(&MAGIC);
    out[2] = VERSION;
    out[3] = KIND_TELEMETRY;
    out[4..6].copy_from_slice(&t.seq.to_le_bytes());
    out[6..8].copy_from_slice(&t.rpm.to_le_bytes());
    out[8..10].copy_from_slice(&t.fps.to_le_bytes());
    out[10..12].copy_from_slice(&t.bat_mv.to_le_bytes());
    out[12] = t.mode;
    let crc = crc32(&out[..13]);
    out[13..17].copy_from_slice(&crc.to_le_bytes());
    17
}

/// Decodifica e valida (cabeçalho + CRC-32) um pacote ESP-NOW recebido.
pub fn decode(raw: &[u8]) -> Option<Packet<'_>> {
    if raw.len() < 10 || raw.len() > MAX_PACKET_LEN {
        return None;
    }
    if raw[0..2] != MAGIC || raw[2] != VERSION {
        return None;
    }
    let body_end = raw.len() - 4;
    let expected_crc = u32::from_le_bytes([
        raw[body_end],
        raw[body_end + 1],
        raw[body_end + 2],
        raw[body_end + 3],
    ]);
    if crc32(&raw[..body_end]) != expected_crc {
        return None;
    }

    let kind = raw[3];
    let seq = u16::from_le_bytes([raw[4], raw[5]]);

    match kind {
        KIND_CMD => {
            if body_end < 12 {
                return None;
            }
            let mode = DisplayMode::from_u8(raw[6])?;
            let brightness = raw[7].min(31);
            let text_rgb = (raw[8], raw[9], raw[10]);
            let text_len = raw[11] as usize;
            if text_len > MAX_TEXT_LEN || body_end != 12 + text_len {
                return None;
            }
            let mut text = [b' '; MAX_TEXT_LEN];
            text[..text_len].copy_from_slice(&raw[12..12 + text_len]);
            Some(Packet::Cmd(CommandPacket {
                seq,
                mode,
                brightness,
                text_rgb,
                text_len: text_len as u8,
                text,
            }))
        }
        KIND_IMG_CHUNK => {
            if body_end < 10 {
                return None;
            }
            let frame_id = u16::from_le_bytes([raw[6], raw[7]]);
            let chunk_idx = raw[8];
            let len = raw[9] as usize;
            if chunk_idx as usize >= IMG_TOTAL_CHUNKS
                || len > CHUNK_DATA_MAX
                || body_end != 10 + len
            {
                return None;
            }
            Some(Packet::ImgChunk(ImgChunkPacket {
                seq,
                frame_id,
                chunk_idx,
                data: &raw[10..10 + len],
            }))
        }
        KIND_IMG_COMMIT => {
            if body_end != 12 {
                return None;
            }
            let frame_id = u16::from_le_bytes([raw[6], raw[7]]);
            let img_crc32 = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]);
            Some(Packet::ImgCommit(ImgCommitPacket {
                seq,
                frame_id,
                img_crc32,
            }))
        }
        KIND_TELEMETRY => {
            if body_end != 13 {
                return None;
            }
            Some(Packet::Telemetry(TelemetryPacket {
                seq,
                rpm: u16::from_le_bytes([raw[6], raw[7]]),
                fps: u16::from_le_bytes([raw[8], raw[9]]),
                bat_mv: u16::from_le_bytes([raw[10], raw[11]]),
                mode: raw[12],
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_cmd() {
        let mut text = [0u8; MAX_TEXT_LEN];
        text[..7].copy_from_slice(b"ORBITER");
        let cmd = CommandPacket {
            seq: 42,
            mode: DisplayMode::Texto,
            brightness: 15,
            text_rgb: (0, 255, 128),
            text_len: 7,
            text,
        };
        let mut buf = [0u8; MAX_PACKET_LEN];
        let n = encode_cmd(&cmd, &mut buf);
        assert!(n <= 250);
        match decode(&buf[..n]) {
            Some(Packet::Cmd(d)) => {
                assert_eq!(d.seq, 42);
                assert_eq!(d.mode, DisplayMode::Texto);
                assert_eq!(d.brightness, 15);
                assert_eq!(d.text_rgb, (0, 255, 128));
                assert_eq!(d.text_len, 7);
                assert_eq!(&d.text[..7], b"ORBITER");
            }
            other => panic!("unexpected {other:?}"),
        }
        // Corrupted byte must be rejected by CRC-32.
        buf[8] ^= 0x01;
        assert!(decode(&buf[..n]).is_none());
    }

    #[test]
    fn roundtrip_img_chunks_and_commit() {
        assert_eq!(IMG_BYTES, 10_440);
        assert_eq!(IMG_TOTAL_CHUNKS, 48);
        let mut buf = [0u8; MAX_PACKET_LEN];
        let payload = [0xABu8; CHUNK_DATA_MAX];
        let n = encode_img_chunk(7, 3, 12, &payload, &mut buf);
        assert_eq!(n, 234);
        match decode(&buf[..n]) {
            Some(Packet::ImgChunk(c)) => {
                assert_eq!(c.seq, 7);
                assert_eq!(c.frame_id, 3);
                assert_eq!(c.chunk_idx, 12);
                assert_eq!(c.data, &payload);
            }
            other => panic!("unexpected {other:?}"),
        }

        let commit = ImgCommitPacket {
            seq: 8,
            frame_id: 3,
            img_crc32: 0x1234_5678,
        };
        let m = encode_img_commit(&commit, &mut buf);
        assert_eq!(m, 16);
        assert_eq!(decode(&buf[..m]), Some(Packet::ImgCommit(commit)));
    }

    #[test]
    fn rgb565_roundtrip() {
        let px = rgb888_to_rgb565(255, 0, 255);
        assert_eq!(rgb565_to_rgb888(px), (255, 0, 255));
        assert_eq!(rgb565_to_rgb888(0), (0, 0, 0));
    }

    #[test]
    fn roundtrip_telemetry() {
        let t = TelemetryPacket {
            seq: 9,
            rpm: 1800,
            fps: 90,
            bat_mv: 6520,
            mode: DisplayMode::Telemetria as u8,
        };
        let mut buf = [0u8; MAX_PACKET_LEN];
        let n = encode_telemetry(&t, &mut buf);
        assert_eq!(n, 17);
        assert_eq!(decode(&buf[..n]), Some(Packet::Telemetry(t)));
    }
}
