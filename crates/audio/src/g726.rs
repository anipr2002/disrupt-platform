//! G.726 ADPCM decoding at 16, 24, 32 and 40 kbit/s, as ITU-T G.726 (12/90) defines it:
//! the adaptive quantiser's scale factor, the adaptive predictor of two poles and six
//! zeros, and the tone and transition detector, in the standard's own fixed-point
//! arithmetic, so the samples are the ones the standard's decoder makes. The state
//! carries from one codeword to the next and across messages, which form one stream.
//!
//! Each step keeps the name the standard's block diagram gives it (ADDA, ANTILOG,
//! FUNCTW, FILTD, LIMB, FILTE, UPA1, UPA2, LIMC, LIMD, UPB, FLOATA, FLOATB, TONE, TRANS,
//! FILTA, FILTB, SUBTC). Values the standard holds in 16 bits are held in `i16`, and
//! the wrapping of its arithmetic is kept where it can happen.

/// The decoder of one G.726 stream at `bits` per codeword (2 to 5).
#[derive(Debug, Clone)]
pub struct G726 {
    bits: u8,
    /// Locked (steady state) step size multiplier.
    yl: i32,
    /// Unlocked (non-steady state) step size multiplier.
    yu: i16,
    /// Short and long term energy estimates.
    dms: i16,
    dml: i16,
    /// Weighting of `yl` against `yu`.
    ap: i16,
    /// The predictor's poles and zeros.
    a: [i16; 2],
    b: [i16; 6],
    /// Signs of the last two partially reconstructed samples.
    pk: [i16; 2],
    /// The last six quantised differences and two reconstructed samples, in the
    /// standard's floating point of four bits of exponent and six of mantissa.
    dq: [i16; 6],
    sr: [i16; 2],
    /// Delayed tone detect.
    td: bool,
    /// ffmpeg's two departures from the standard, for checking every other step against
    /// its decoder bit for bit: its step size rounds the mix of the two multipliers as
    /// one sum, and its zeros leak at 2^-8 at 40 kbit/s too.
    like_ffmpeg: bool,
}

/// One rate's tables: the inverse quantiser's log magnitudes, the scale factor's
/// multipliers and the speed control's values, by codeword.
struct Tables {
    dqln: &'static [i16],
    wi: &'static [i32],
    fi: &'static [i16],
}

const TABLES_16: Tables = Tables {
    dqln: &[116, 365, 365, 116],
    wi: &[-704, 14048, 14048, -704],
    fi: &[0, 0xE00, 0xE00, 0],
};

const TABLES_24: Tables = Tables {
    dqln: &[-2048, 135, 273, 373, 373, 273, 135, -2048],
    wi: &[-128, 960, 4384, 18624, 18624, 4384, 960, -128],
    fi: &[0, 0x200, 0x400, 0xE00, 0xE00, 0x400, 0x200, 0],
};

const TABLES_32: Tables = Tables {
    dqln: &[
        -2048, 4, 135, 213, 273, 323, 373, 425, 425, 373, 323, 273, 213, 135, 4, -2048,
    ],
    wi: &[
        -384, 576, 1312, 2048, 3584, 6336, 11360, 35904, 35904, 11360, 6336, 3584, 2048, 1312, 576,
        -384,
    ],
    fi: &[
        0, 0, 0, 0x200, 0x200, 0x200, 0x600, 0xE00, 0xE00, 0x600, 0x200, 0x200, 0x200, 0, 0, 0,
    ],
};

const TABLES_40: Tables = Tables {
    dqln: &[
        -2048, -66, 28, 104, 169, 224, 274, 318, 358, 395, 429, 459, 488, 514, 539, 566, 566, 539,
        514, 488, 459, 429, 395, 358, 318, 274, 224, 169, 104, 28, -66, -2048,
    ],
    wi: &[
        448, 448, 768, 1248, 1280, 1312, 1856, 3200, 4512, 5728, 7008, 8960, 11456, 14080, 16928,
        22272, 22272, 16928, 14080, 11456, 8960, 7008, 5728, 4512, 3200, 1856, 1312, 1280, 1248,
        768, 448, 448,
    ],
    fi: &[
        0, 0, 0, 0, 0, 0x200, 0x200, 0x200, 0x200, 0x200, 0x400, 0x600, 0x800, 0xA00, 0xC00, 0xC00,
        0xC00, 0xC00, 0xA00, 0x800, 0x600, 0x400, 0x200, 0x200, 0x200, 0x200, 0x200, 0, 0, 0, 0, 0,
    ],
};

/// The number of powers of two below `value`, up to 15.
fn quan(value: i32) -> i32 {
    (0..15).find(|i| value < 1 << i).unwrap_or(15)
}

/// The product of a predictor coefficient and a sample in the standard's floating point.
fn fmult(an: i32, srn: i32) -> i32 {
    let anmag = if an > 0 { an } else { (-an) & 0x1FFF };
    let anexp = quan(anmag) - 6;
    let anmant = if anmag == 0 {
        32
    } else if anexp >= 0 {
        anmag >> anexp
    } else {
        anmag << -anexp
    };
    let wanexp = anexp + ((srn >> 6) & 0xF) - 13;
    let wanmant = (anmant * (srn & 0o77) + 0x30) >> 4;
    let product = if wanexp >= 0 {
        (wanmant << wanexp) & 0x7FFF
    } else {
        wanmant >> -wanexp
    };
    if (an ^ srn) < 0 { -product } else { product }
}

/// A magnitude in the standard's floating point, made negative by `negative`.
fn float(magnitude: i32, negative: bool) -> i16 {
    let exp = quan(magnitude);
    let value = (exp << 6) + ((magnitude << 6) >> exp);
    (if negative { value - 0x400 } else { value }) as i16
}

impl G726 {
    /// A decoder at `bits` per codeword: 2, 3, 4 or 5, for 16, 24, 32 or 40 kbit/s.
    pub fn new(bits: u8) -> Option<G726> {
        (2..=5).contains(&bits).then_some(G726 {
            bits,
            yl: 34816,
            yu: 544,
            dms: 0,
            dml: 0,
            ap: 0,
            a: [0; 2],
            b: [0; 6],
            pk: [0; 2],
            dq: [32; 6],
            sr: [32; 2],
            td: false,
            like_ffmpeg: false,
        })
    }

    /// A decoder with ffmpeg's departures from the standard, to check the rest against it.
    #[cfg(test)]
    pub(crate) fn like_ffmpeg(bits: u8) -> Option<G726> {
        G726::new(bits).map(|decoder| G726 {
            like_ffmpeg: true,
            ..decoder
        })
    }

    /// Bits per codeword: 2 to 5.
    pub fn bits(&self) -> u8 {
        self.bits
    }

    fn tables(&self) -> &'static Tables {
        match self.bits {
            2 => &TABLES_16,
            3 => &TABLES_24,
            4 => &TABLES_32,
            _ => &TABLES_40,
        }
    }

    fn step_size(&self) -> i32 {
        if self.ap >= 256 {
            return i32::from(self.yu);
        }
        let al = i32::from(self.ap >> 2);
        if self.like_ffmpeg {
            return (self.yl + (i32::from(self.yu) - (self.yl >> 6)) * al) >> 6;
        }
        // MIX: the product of the difference and the speed, its magnitude truncated.
        let mut y = self.yl >> 6;
        let dif = i32::from(self.yu) - y;
        if dif > 0 {
            y += (dif * al) >> 6;
        } else if dif < 0 {
            y += (dif * al + 0x3F) >> 6;
        }
        y
    }

    /// One codeword's sample, 16 bits from the standard's 14.
    pub fn decode(&mut self, code: u8) -> i16 {
        let tables = self.tables();
        let i = usize::from(code) & ((1 << self.bits) - 1);
        let sezi = self
            .b
            .iter()
            .zip(self.dq)
            .map(|(b, dq)| fmult(i32::from(b >> 2), i32::from(dq)))
            .sum::<i32>() as i16;
        let sez = sezi >> 1;
        let pole = fmult(i32::from(self.a[1] >> 2), i32::from(self.sr[1]))
            + fmult(i32::from(self.a[0] >> 2), i32::from(self.sr[0]));
        let sei = (i32::from(sezi) + pole) as i16;
        let se = sei >> 1;
        let y = self.step_size() as i16;
        // ADDA and ANTILOG: the quantised difference, sign and magnitude.
        let negative = i & (1 << (self.bits - 1)) != 0;
        let dql = (i32::from(tables.dqln[i]) + i32::from(y >> 2)) as i16;
        let dq: i16 = if dql < 0 {
            if negative { i16::MIN } else { 0 }
        } else {
            let dex = (dql >> 7) & 15;
            let dqt = 128 + i32::from(dql & 127);
            let magnitude = ((dqt << 7) >> (14 - dex)) as i16;
            if negative {
                (i32::from(magnitude) - 0x8000) as i16
            } else {
                magnitude
            }
        };
        let sr = if dq < 0 {
            (i32::from(se) - i32::from(dq & 0x3FFF)) as i16
        } else {
            (i32::from(se) + i32::from(dq)) as i16
        };
        let dqsez = (i32::from(sr) - i32::from(se) + i32::from(sez)) as i16;
        self.update(
            i32::from(y),
            tables.wi[i],
            i32::from(tables.fi[i]),
            dq,
            sr,
            dqsez,
        );
        (i32::from(sr) << 2).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
    }

    fn update(&mut self, y: i32, wi: i32, fi: i32, dq: i16, sr: i16, dqsez: i16) {
        let pk0: i16 = i16::from(dqsez < 0);
        let mag = i32::from(dq & 0x7FFF);
        // TRANS: a transition from a tone, as a modem's.
        let ylint = self.yl >> 15;
        let ylfrac = (self.yl >> 10) & 0x1F;
        let thr2 = if ylint > 9 {
            31 << 10
        } else {
            (32 + ylfrac) << ylint
        };
        let dqthr = (thr2 + (thr2 >> 1)) >> 1;
        let transition = self.td && mag > dqthr;

        // FUNCTW, FILTD, LIMB: the unlocked step size multiplier.
        self.yu = (y + ((wi - y) >> 5)).clamp(544, 5120) as i16;
        // FILTE: the locked one.
        self.yl += i32::from(self.yu) + ((-self.yl) >> 6);

        let mut a2p: i32 = 0;
        if transition {
            self.a = [0; 2];
            self.b = [0; 6];
        } else {
            let pks1 = pk0 ^ self.pk[0];
            // UPA2 and LIMC: the second pole.
            a2p = i32::from(self.a[1]) - i32::from(self.a[1] >> 7);
            if dqsez != 0 {
                let fa1 = if pks1 != 0 {
                    i32::from(self.a[0])
                } else {
                    -i32::from(self.a[0])
                };
                if fa1 < -8191 {
                    a2p -= 0x100;
                } else if fa1 > 8191 {
                    a2p += 0xFF;
                } else {
                    a2p += fa1 >> 5;
                }
                a2p = i32::from(a2p as i16);
                if pk0 ^ self.pk[1] != 0 {
                    if a2p <= -12160 {
                        a2p = -12288;
                    } else if a2p >= 12416 {
                        a2p = 12288;
                    } else {
                        a2p -= 0x80;
                    }
                } else if a2p <= -12416 {
                    a2p = -12288;
                } else if a2p >= 12160 {
                    a2p = 12288;
                } else {
                    a2p += 0x80;
                }
            }
            self.a[1] = a2p as i16;
            // UPA1 and LIMD: the first pole.
            let mut a0 = i32::from(self.a[0]) - i32::from(self.a[0] >> 8);
            if dqsez != 0 {
                a0 += if pks1 == 0 { 192 } else { -192 };
            }
            let a1ul = 15360 - a2p;
            self.a[0] = a0.clamp(-a1ul, a1ul) as i16;
            // UPB: the zeros, leaking more slowly at 40 kbit/s.
            let leak = if self.bits == 5 && !self.like_ffmpeg {
                9
            } else {
                8
            };
            for (b, past) in self.b.iter_mut().zip(self.dq) {
                let mut next = i32::from(*b) - i32::from(*b >> leak);
                if dq & 0x7FFF != 0 {
                    next += if (i32::from(dq) ^ i32::from(past)) >= 0 {
                        128
                    } else {
                        -128
                    };
                }
                *b = next as i16;
            }
        }

        // FLOATA: the quantised difference into the predictor's history.
        self.dq.rotate_right(1);
        self.dq[0] = if mag == 0 {
            if dq >= 0 { 0x20 } else { 0xFC20_u16 as i16 }
        } else {
            float(mag, dq < 0)
        };
        // FLOATB: the reconstructed sample too.
        self.sr[1] = self.sr[0];
        let sr = i32::from(sr);
        self.sr[0] = if sr == 0 {
            0x20
        } else if sr > 0 {
            float(sr, false)
        } else if sr > -32768 {
            float(-sr, true)
        } else {
            0xFC20_u16 as i16
        };
        self.pk[1] = self.pk[0];
        self.pk[0] = pk0;

        // TONE: whether the next sample may be a tone.
        self.td = !transition && a2p < -11776;

        // FILTA, FILTB, SUBTC: how fast the scale factor adapts.
        self.dms = (i32::from(self.dms) + ((fi - i32::from(self.dms)) >> 5)) as i16;
        self.dml = (i32::from(self.dml) + (((fi << 2) - i32::from(self.dml)) >> 7)) as i16;
        let ap = i32::from(self.ap);
        self.ap = if transition {
            256
        } else if y < 1536
            || self.td
            || ((i32::from(self.dms) << 2) - i32::from(self.dml)).abs() >= i32::from(self.dml) >> 3
        {
            ap + ((0x200 - ap) >> 4)
        } else {
            ap + ((-ap) >> 4)
        } as i16;
    }
}

/// The codewords of `bits` each in `data`: packed from each octet's least significant
/// bit (RFC 3551, section 4.5.4), or from its most for AAL2.
pub fn codewords(data: &[u8], bits: u8, aal2: bool) -> Vec<u8> {
    let bits = usize::from(bits);
    let count = data.len() * 8 / bits.max(1);
    let mask = (1u32 << bits) - 1;
    let mut out = Vec::with_capacity(count);
    let mut held: u32 = 0;
    let mut have = 0;
    for byte in data {
        if aal2 {
            held = (held << 8) | u32::from(*byte);
            have += 8;
            while have >= bits {
                have -= bits;
                out.push(((held >> have) & mask) as u8);
            }
            held &= (1 << have) - 1;
        } else {
            held |= u32::from(*byte) << have;
            have += 8;
            while have >= bits {
                out.push((held & mask) as u8);
                held >>= bits;
                have -= bits;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codewords_should_be_read_from_the_least_significant_bit_by_rfc_3551() {
        // Two 4-bit codewords in one octet: the first in the low half.
        assert_eq!(codewords(&[0xA5], 4, false), [0x5, 0xA]);
        // Eight 3-bit codewords, 0 to 7, in three octets.
        let packed = (0..8u32).fold(0u32, |all, i| all | (i << (i * 3)));
        let bytes = packed.to_le_bytes();
        assert_eq!(codewords(&bytes[..3], 3, false), [0, 1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn codewords_should_be_read_from_the_most_significant_bit_for_aal2() {
        assert_eq!(codewords(&[0xA5], 4, true), [0xA, 0x5]);
        assert_eq!(codewords(&[0b1001_1100], 2, true), [2, 1, 3, 0]);
    }

    #[test]
    fn decoder_should_be_made_only_for_two_to_five_bits() {
        assert!(G726::new(1).is_none());
        assert!(G726::new(6).is_none());
        assert!(G726::new(4).is_some());
    }

    #[test]
    fn zeros_should_leak_at_2_to_the_minus_9_only_at_40_kbits() {
        // A codeword of no difference leaves only the leak on each zero.
        for (bits, left) in [(5, 511), (4, 510), (3, 510)] {
            let mut decoder = G726::new(bits).expect("a decoder");
            decoder.b = [512; 6];
            decoder.decode(0);
            assert_eq!(decoder.b[0], left, "{bits} bits");
        }
        let mut ffmpeg = G726::like_ffmpeg(5).expect("a decoder");
        ffmpeg.b = [512; 6];
        ffmpeg.decode(0);
        assert_eq!(ffmpeg.b[0], 510);
    }

    #[test]
    fn fmult_should_multiply_in_the_standards_floating_point() {
        // A zero coefficient against the initial history gives nothing.
        assert_eq!(fmult(0, 32), 0);
        // Opposite signs give a negative product.
        assert!(fmult(-4096, 0x20 + (10 << 6)) <= 0);
        assert!(fmult(4096, 0x20 + (10 << 6)) >= 0);
    }
}
