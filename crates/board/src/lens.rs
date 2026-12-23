//! Lens correction files (.cor), which straighten the pillow shape a flat field lens leaves.
//!
//! The board holds a 65 by 65 table of offsets. The layout follows MeerK40t (MIT licence).

const SIDE: usize = 65;

/// Mirror units per mm for the B6's 150 mm lens, from ComMarker's own jcz150.cor and
/// markcfg7: the full swing covers 157.5 mm.
pub const UNITS_PER_MM: f64 = 65536.0 / 157.5;

/// Half the lens's rated 150 mm square. The mirrors can swing a little further.
pub(crate) const REACH: f64 = 75.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Lens {
    /// Offsets in mirror units, with the sign in the top bit.
    pub(crate) table: Vec<[u16; 2]>,
    /// The scale the table was made for.
    pub units_per_mm: f64,
}

impl Lens {
    pub fn load(path: &std::path::Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(&bytes).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn parse(b: &[u8]) -> Result<Self, String> {
        // The older kind names itself, in UTF-16, and stores 8-byte floats. The other has 4-byte integers.
        let old: Vec<u8> = "LMC1COR_1.0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let floats = b.starts_with(&old);
        if !floats && !b.starts_with(b"JCZ_COR_2") {
            return Err("this does not look like a lens correction file".into());
        }
        let (start, size) = if floats { (old.len() + 0x1FA, 8) } else { (old.len() + 0xE, 4) };
        let body = b.get(start..start + SIDE * SIDE * 2 * size).ok_or("too short to be a lens correction file")?;
        let values = body
            .chunks_exact(size)
            .map(|c| {
                let v = if floats {
                    f64::from_le_bytes(c.try_into().unwrap()).round()
                } else {
                    i32::from_le_bytes(c.try_into().unwrap()) as f64
                };
                // Real corrections are a few percent of the field. Larger means a different layout.
                if v.is_finite() && v.abs() <= 8000.0 {
                    Ok(if v < 0.0 { -v as u16 | 0x8000 } else { v as u16 })
                } else {
                    Err("this does not look like a lens correction file".to_string())
                }
            })
            .collect::<Result<Vec<u16>, _>>()?;
        // The 44th number in the older header, the only one in the newer.
        let at = if floats { 24 + 43 * 8 } else { 28 };
        let units_per_mm = f64::from_le_bytes(b[at..at + 8].try_into().unwrap());
        if !(100.0..=2000.0).contains(&units_per_mm) {
            return Err("this lens correction file has no usable scale".into());
        }
        Ok(Self { units_per_mm, table: values.chunks_exact(2).map(|c| [c[0], c[1]]).collect() })
    }

    /// The largest offset, in mirror units.
    pub fn largest(&self) -> u16 {
        self.table.iter().flatten().map(|v| v & 0x7FFF).max().unwrap_or(0)
    }

    /// Single commands that load the table. The board does not answer them.
    pub(crate) fn lines(&self) -> impl Iterator<Item = [u16; 5]> + '_ {
        self.table.iter().enumerate().map(|(i, v)| [0x10, v[0], v[1], (i > 0) as u16, 0])
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn sample() -> Lens {
        Lens { table: (0..SIDE * SIDE).map(|i| [i as u16 % 900, 0x8000 | 7]).collect(), units_per_mm: 416.0952380952381 }
    }

    #[test]
    fn both_kinds_of_file_give_the_same_table() {
        let offset = |i: usize| if i % 2 == 0 { (i / 2 % 900) as i32 } else { -7 };
        let mut new = vec![0u8; 0x16 + 0xE];
        let mut old: Vec<u8> = "LMC1COR_1.0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        old.resize(0x16 + 0x1FA, 0);
        new[..11].copy_from_slice(b"JCZ_COR_2_1"); // As in ComMarker's file.
        new[28..36].copy_from_slice(&sample().units_per_mm.to_le_bytes());
        old[24 + 43 * 8..24 + 44 * 8].copy_from_slice(&sample().units_per_mm.to_le_bytes());
        for i in 0..SIDE * SIDE * 2 {
            new.extend(offset(i).to_le_bytes());
            old.extend((offset(i) as f64).to_le_bytes());
        }
        assert_eq!(Lens::parse(&new).unwrap(), sample());
        assert_eq!(Lens::parse(&old).unwrap(), sample());
        assert_eq!(sample().largest(), 899);
        assert!(Lens::parse(&new[..5000]).unwrap_err().contains("too short"));
        assert!(Lens::parse(&vec![0x55; 80_000]).unwrap_err().contains("does not look like"));
        let mut huge = new;
        huge[36..40].copy_from_slice(&90_000i32.to_le_bytes());
        assert!(Lens::parse(&huge).unwrap_err().contains("does not look like"));
    }
}
