//! Descompressor LZO1X com limites verificados.
use crate::lang::tr;
use crate::*;

/// Acrescenta a `out` no máximo `max` bytes descomprimidos.
pub fn decompress(src: &[u8], out: &mut Vec<u8>, max: usize) -> Result<()> {
    let base = out.len();
    let mut ip = 0usize;
    fn byte(src: &[u8], ip: &mut usize) -> Result<usize> {
        let v = slice(src, *ip, 1)?[0];
        *ip += 1;
        Ok(v.into())
    }
    fn long(src: &[u8], ip: &mut usize, start: usize) -> Result<usize> {
        let mut n = start;
        loop {
            match byte(src, ip)? {
                0 => n += 255,
                v => return Ok(n + v),
            }
        }
    }
    // Literais que vieram antes do código atual: 0, 1 a 3, ou 4 e mais.
    let mut state = 0usize;
    if let Some(&b) = src.first() {
        if b > 17 {
            let n = usize::from(b) - 17;
            ip = 1;
            out.extend_from_slice(slice(src, ip, n)?);
            ip += n;
            state = n.min(4);
        }
    }
    loop {
        let t = byte(src, &mut ip)?;
        let (dist, len, tail);
        if t >= 64 {
            dist = 1 + ((t >> 2) & 7) + (byte(src, &mut ip)? << 3);
            len = (t >> 5) + 1;
            tail = t & 3;
        } else if t >= 32 {
            len = 2 + if t & 31 == 0 { long(src, &mut ip, 31)? } else { t & 31 };
            let v = usize::from(u16le(src, ip)?);
            ip += 2;
            dist = 1 + (v >> 2);
            tail = v & 3;
        } else if t >= 16 {
            len = 2 + if t & 7 == 0 { long(src, &mut ip, 7)? } else { t & 7 };
            let v = usize::from(u16le(src, ip)?);
            ip += 2;
            let d = ((t & 8) << 11) + (v >> 2);
            if d == 0 {
                return ensure(ip == src.len() && len == 3, tr("Fim de bloco LZO inválido", "Invalid LZO block end"));
            }
            dist = d + 0x4000;
            tail = v & 3;
        } else if state == 0 {
            let n = 3 + if t == 0 { long(src, &mut ip, 15)? } else { t };
            out.extend_from_slice(slice(src, ip, n)?);
            ip += n;
            ensure(out.len() - base <= max, tr("Bloco LZO excede o limite", "LZO block exceeds the limit"))?;
            state = 4;
            continue;
        } else {
            let h = byte(src, &mut ip)?;
            if state == 4 {
                dist = 0x801 + (t >> 2) + (h << 2);
                len = 3;
            } else {
                dist = 1 + (t >> 2) + (h << 2);
                len = 2;
            }
            tail = t & 3;
        }
        ensure(dist <= out.len() - base && out.len() - base + len <= max, tr("Bloco LZO corrompido", "Corrupted LZO block"))?;
        for _ in 0..len {
            out.push(out[out.len() - dist]);
        }
        out.extend_from_slice(slice(src, ip, tail)?);
        ip += tail;
        state = tail;
    }
}
