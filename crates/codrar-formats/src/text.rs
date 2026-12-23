//! Textos dos pacotes. Ler e gravar de volta sem mexer dá os mesmos bytes: a codificação, a marca do começo, as quebras
//! de linha e os zeros do fim continuam como eram.

/// Como o texto estava gravado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Form {
    /// UTF-8, ou um byte por letra (Windows-1252), que é o que os jogos usam.
    pub utf8: bool,
    pub bom: bool,
    pub crlf: bool,
    /// Alguns textos dos jogos terminam com bytes zero.
    pub zeros: usize,
}

const BOM: &[u8] = b"\xef\xbb\xbf";
const HIGH: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";

/// A letra no Windows-1252.
pub fn byte(c: char) -> Option<u8> {
    match u32::from(c) {
        n @ (0..=0x7f | 0xa0..=0xff) => Some(n as u8),
        _ => HIGH.chars().position(|h| h == c).map(|i| 0x80 + i as u8),
    }
}

fn letter(b: u8) -> char {
    match b {
        0x80..=0x9f => HIGH.chars().nth(usize::from(b - 0x80)).unwrap_or('?'),
        _ => char::from(b),
    }
}

/// O texto de bytes em UTF-8 ou, se eles não forem isso, com um byte por letra.
pub fn decode(b: &[u8]) -> String {
    std::str::from_utf8(b).map_or_else(|_| b.iter().map(|&b| letter(b)).collect(), str::to_owned)
}

/// Lê um texto. Sem resposta se os bytes não parecem um. `game` diz se um texto só com letras sem acento vai para um
/// pacote do jogo, onde uma letra nova precisa caber em um byte.
pub fn read(data: &[u8], game: bool) -> Option<(String, Form)> {
    let end = data.iter().rposition(|&b| b != 0).map_or(0, |p| p + 1);
    let body = data[..end].strip_prefix(BOM).unwrap_or(&data[..end]);
    let odd = body.iter().filter(|&&c| c < 9 || (c > 13 && c < 32 && c != 27)).count();
    if body.contains(&0) || odd * 50 > body.len() || end == 0 && !data.is_empty() {
        return None;
    }
    let bom = body.len() < end;
    let text = decode(body);
    let utf8 = bom || if body.is_ascii() { !game } else { std::str::from_utf8(body).is_ok() };
    let (lines, crlf) = (text.matches('\n').count(), text.matches("\r\n").count());
    // Quebras misturadas continuam como estão: as do Windows só saem do texto se todas as linhas forem assim.
    let form = Form { utf8, bom, crlf: crlf > 0 && crlf == lines, zeros: data.len() - end };
    Some((if form.crlf { text.replace("\r\n", "\n") } else { text }, form))
}

impl Form {
    /// Um arquivo novo.
    pub fn new(game: bool) -> Self {
        Self { utf8: !game, bom: false, crlf: true, zeros: 0 }
    }

    /// Os bytes do texto. Na falha, a letra que não cabe em um byte.
    pub fn write(&self, text: &str) -> Result<Vec<u8>, char> {
        let text = if self.crlf { text.replace("\r\n", "\n").replace('\n', "\r\n") } else { text.to_owned() };
        let mut out = if self.bom { BOM.to_vec() } else { Vec::new() };
        if self.utf8 {
            out.extend(text.as_bytes());
        } else {
            for c in text.chars() {
                out.push(byte(c).ok_or(c)?);
            }
        }
        out.resize(out.len() + self.zeros, 0);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volta_aos_mesmos_bytes() {
        let all: Vec<u8> = (1..=255u8).filter(|b| !(1..9).contains(b) && !(14..32).contains(b)).collect();
        for data in [&b"main()\r\n{\r\n}\r\n"[..], b"a\nb\n", b"a\r\nb\nc", b"", b"cfg\0", b"\xef\xbb\xbfcom marca\r\n", "ação\n".as_bytes(), b"a\xe7\xe3o \x92\x80", &all] {
            for game in [false, true] {
                let (text, form) = read(data, game).unwrap();
                assert_eq!(form.write(&text).unwrap(), data, "{text:?}");
            }
        }
        assert!(read(b"a\0b", true).is_none() && read(&[0, 0], true).is_none() && read(&[1; 90], true).is_none());
        // Num texto sem acentos, uma letra nova segue o lugar onde ele está.
        let write = |game, text: &str| read(b"a", game).unwrap().1.write(text);
        assert_eq!((write(true, "é’"), write(false, "é"), write(true, "ж")), (Ok(vec![0xe9, 0x92]), Ok("é".into()), Err('ж')));
    }
}
