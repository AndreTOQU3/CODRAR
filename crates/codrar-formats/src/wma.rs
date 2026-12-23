//! WMA pelo decodificador do próprio Windows (Media Foundation).
use crate::lang::tr;
use crate::t;
use crate::audio::{Pcm, Wma};
use crate::*;

#[cfg(not(windows))]
pub fn decode(_: &Wma) -> Result<Pcm> {
    bad(tr("WMA só é decodificado no Windows", "WMA is only decoded on Windows"))
}

#[cfg(windows)]
pub fn decode(w: &Wma) -> Result<Pcm> {
    ensure(w.block_align > 0 && !w.data.is_empty(), tr("WMA inválido", "Invalid WMA"))?;
    let samples = mf::decode(w).map_err(|e| {
        Error::Invalid(t!("O Windows não decodificou este WMA ({}). Edições N precisam do Media Feature Pack.", "Windows could not decode this WMA ({}). N editions need the Media Feature Pack.", e.message()))
    })?;
    Ok(Pcm { rate: w.rate, channels: w.channels, samples, codec: "WMA" })
}

#[cfg(windows)]
mod mf {
    use super::Wma;
    use std::mem::ManuallyDrop;
    use windows::Win32::System::LibraryLoader::LoadLibraryW;
    use windows::Win32::Media::Audio::WAVEFORMATEX;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::*;
    use windows::core::{GUID, Result};

    const WMA_DECODER: GUID = GUID::from_u128(0x2eeb4adf_4578_4d10_bca7_bb955f56320a);

    fn media_type(tag: u16, ch: u16, rate: u32, bps: u32, align: u16, bits: u16, extra: &[u8]) -> Result<IMFMediaType> {
        let head = WAVEFORMATEX {
            wFormatTag: tag,
            nChannels: ch,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: bps,
            nBlockAlign: align,
            wBitsPerSample: bits,
            cbSize: extra.len() as u16,
        };
        let size = size_of::<WAVEFORMATEX>();
        // u32 garante o alinhamento da estrutura.
        let mut buf = vec![0u32; (size + extra.len()).div_ceil(4)];
        unsafe {
            let p = buf.as_mut_ptr().cast::<u8>();
            std::ptr::write_unaligned(p.cast(), head);
            std::ptr::copy_nonoverlapping(extra.as_ptr(), p.add(size), extra.len());
            let t = MFCreateMediaType()?;
            MFInitMediaTypeFromWaveFormatEx(&t, buf.as_ptr().cast(), (size + extra.len()) as u32)?;
            Ok(t)
        }
    }

    fn sample(data: &[u8]) -> Result<IMFSample> {
        unsafe {
            let buffer = MFCreateMemoryBuffer(data.len() as u32)?;
            let mut p = std::ptr::null_mut();
            buffer.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(data.len() as u32)?;
            let s = MFCreateSample()?;
            s.AddBuffer(&buffer)?;
            Ok(s)
        }
    }

    /// Retira tudo o que o decodificador já tem pronto.
    fn drain(dec: &IMFTransform, out: &mut Vec<i16>) -> Result<()> {
        unsafe {
            let need = dec.GetOutputStreamInfo(0)?.cbSize.max(1 << 16);
            loop {
                let holder = MFCreateSample()?;
                let buffer = MFCreateMemoryBuffer(need)?;
                holder.AddBuffer(&buffer)?;
                let mut slot = [MFT_OUTPUT_DATA_BUFFER { pSample: ManuallyDrop::new(Some(holder)), ..Default::default() }];
                let mut status = 0;
                let r = dec.ProcessOutput(0, &mut slot, &mut status);
                let [mut slot] = slot;
                ManuallyDrop::drop(&mut slot.pSample);
                ManuallyDrop::drop(&mut slot.pEvents);
                match r {
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                    other => other?,
                }
                let (mut p, mut len) = (std::ptr::null_mut(), 0);
                buffer.Lock(&mut p, None, Some(&mut len))?;
                let bytes = std::slice::from_raw_parts(p, len as usize);
                out.extend(bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])));
                buffer.Unlock()?;
                if len == 0 {
                    return Ok(());
                }
            }
        }
    }

    pub fn decode(w: &Wma) -> Result<Vec<i16>> {
        unsafe {
            // Falta nas edições N. O programa carrega esta DLL sob demanda, então confere antes de usar.
            LoadLibraryW(windows::core::w!("mfplat.dll"))?;
            // Já inicializado em outro modo também serve.
            let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let r = run(w);
            if com {
                CoUninitialize();
            }
            r
        }
    }

    fn run(w: &Wma) -> Result<Vec<i16>> {
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
            let r = (|| {
                let dec: IMFTransform = CoCreateInstance(&WMA_DECODER, None, CLSCTX_INPROC_SERVER)?;
                // WMAUDIO2WAVEFORMAT tem 10 bytes extras, e estes jogos gravam menos.
                let mut extra = w.extra.clone();
                extra.resize(10, 0);
                let input = media_type(0x161, w.channels, w.rate, w.bytes_per_second, w.block_align as u16, 16, &extra)?;
                let align = w.channels * 2;
                let output = media_type(1, w.channels, w.rate, w.rate * u32::from(align), align, 16, &[])?;
                dec.SetInputType(0, &input, 0)?;
                dec.SetOutputType(0, &output, 0)?;
                dec.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
                let mut out = Vec::new();
                for packet in w.data.chunks_exact(w.block_align as usize) {
                    dec.ProcessInput(0, &sample(packet)?, 0)?;
                    drain(&dec, &mut out)?;
                }
                dec.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)?;
                drain(&dec, &mut out)?;
                if let Some(n) = w.frames {
                    out.truncate(n as usize * usize::from(w.channels));
                }
                Ok(out)
            })();
            let _ = MFShutdown();
            r
        }
    }
}
