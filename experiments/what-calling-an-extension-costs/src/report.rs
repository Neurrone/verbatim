//! What is printed and kept: one sentence a case, and every sample.

use std::fmt::Write as _;

use crate::ms;

#[derive(Default)]
pub struct Report {
    pub csv: String,
}

impl Report {
    pub fn note(&mut self, text: &str) {
        println!("{text}");
    }

    /// The nearest-rank median and 90th percentile, and the worst.
    pub fn line(&mut self, who: &str, case: &str, pace: &str, first: Option<i64>, mut took: Vec<i64>) {
        let _ = write!(self.csv, "\"{who}\",\"{case}\",\"{pace}\",");
        let _ = write!(self.csv, "{}", first.map_or(String::new(), |first| format!("{:.4}", ms(first))));
        for sample in &took {
            let _ = write!(self.csv, ",{:.4}", ms(*sample));
        }
        self.csv.push('\n');
        took.sort_unstable();
        let at = |percent: usize| ms(took[(took.len() * percent).div_ceil(100) - 1]);
        let first = first.map_or(String::new(), |first| format!(", first call {:.4}", ms(first)));
        println!(
            "{who}; {case}; {pace}; {} samples, in ms: median {:.4}, 90th percentile {:.4}, worst {:.4}{first}.",
            took.len(), at(50), at(90), at(100),
        );
    }
}
