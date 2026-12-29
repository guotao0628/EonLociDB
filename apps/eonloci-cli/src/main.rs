use eonloci_domain::{Query, Reading};
use std::process::ExitCode;
fn example() -> String {
    let data = [
        ('A', [1, 5], 16, Some(29)),
        ('B', [5, 5], 16, Some(46)),
        ('C', [10, 4], 16, Some(32)),
        ('D', [11, 5], 16, Some(50)),
        ('E', [3, 8], 16, Some(30)),
        ('F', [4, 3], 16, None),
        ('B', [5, 5], 12, Some(37)),
    ]
    .map(|(station, cell, hour, rain_mm)| Reading {
        station,
        cell,
        hour,
        rain_mm,
    });
    Query {
        x: 0..=10,
        y: 0..=10,
        hour: 16,
        above_mm: 30,
    }
    .select(&data)
    .into_iter()
    .map(|(r, mm)| format!("{} {:02}:00 {mm} mm", r.station, r.hour))
    .collect::<Vec<_>>()
    .join("\n")
}
fn main() -> ExitCode {
    if !std::env::args_os().skip(1).eq(["example"]) {
        eprintln!("Usage: eonloci-cli example");
        return ExitCode::from(2);
    }
    println!("{}", example());
    ExitCode::SUCCESS
}
#[test]
fn reference_result() {
    assert_eq!(example(), "B 16:00 46 mm\nC 16:00 32 mm");
}
