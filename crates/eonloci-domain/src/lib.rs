//! Offline reference for a single synthetic day. Coordinates are local grid cells.
#[derive(Clone, Copy)]
pub struct Reading {
    pub station: char,
    pub cell: [i32; 2],
    pub hour: u8,
    pub rain_mm: Option<u16>,
}

pub struct Query {
    pub x: std::ops::RangeInclusive<i32>,
    pub y: std::ops::RangeInclusive<i32>,
    pub hour: u8,
    pub above_mm: u16,
}

impl Query {
    pub fn select<'a>(&self, data: &'a [Reading]) -> Vec<(&'a Reading, u16)> {
        data.iter()
            .filter_map(|row| {
                let mm = row.rain_mm?;
                (row.hour == self.hour
                    && self.hour < 24
                    && mm > self.above_mm
                    && self.x.contains(&row.cell[0])
                    && self.y.contains(&row.cell[1]))
                .then_some((row, mm))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const R: Reading = Reading {
        station: 'A',
        cell: [0, 10],
        hour: 16,
        rain_mm: Some(31),
    };
    fn query() -> Query {
        Query {
            x: 0..=10,
            y: 0..=10,
            hour: 16,
            above_mm: 30,
        }
    }
    #[test]
    fn includes_boundary() {
        assert_eq!(query().select(&[R]).len(), 1);
    }
    #[test]
    fn excludes_outside_and_wrong_time() {
        assert!(
            query()
                .select(&[
                    Reading {
                        cell: [-1, 10],
                        ..R
                    },
                    Reading { cell: [0, 11], ..R },
                    Reading { hour: 15, ..R }
                ])
                .is_empty()
        );
    }
    #[test]
    fn excludes_missing_and_equal() {
        assert!(
            query()
                .select(&[
                    Reading { rain_mm: None, ..R },
                    Reading {
                        rain_mm: Some(30),
                        ..R
                    }
                ])
                .is_empty()
        );
    }
}
pub mod model;
