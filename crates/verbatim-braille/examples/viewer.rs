//! A terminal diagnostic for translation and routing; no hardware is opened.

use std::io::{self, BufRead};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::path::PathBuf;
    use verbatim_braille::DisplayBuffer;

    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let [table, width] = arguments.as_slice() else {
        return Err("usage: viewer <absolute table> <cell count>".into());
    };
    let table = PathBuf::from(table);
    if !table.is_absolute() {
        return Err("table path must be absolute".into());
    }
    let directory = table
        .parent()
        .ok_or("table has no directory")?
        .to_path_buf();
    let louis = verbatim_braille::RustLouis::load(&[table], &[directory])?;
    let width: usize = width.to_str().ok_or("invalid cell count")?.parse()?;
    let mut buffer = DisplayBuffer::new(width)?;
    eprintln!("Enter text, :next, :back, :route N (zero-based), or :quit.");
    for line in io::stdin().lock().lines() {
        let line = line?;
        if line == ":quit" {
            break;
        }
        match line.as_str() {
            ":next" => {
                buffer.pan(true)?;
            }
            ":back" => {
                buffer.pan(false)?;
            }
            _ if line.starts_with(":route ") => {
                let position: usize = line
                    .strip_prefix(":route ")
                    .ok_or("missing routing index")?
                    .parse()?;
                let frame = buffer.frame(0);
                println!(
                    "source scalar: {:?}",
                    buffer.route(frame.generation, position)
                );
                continue;
            }
            _ => buffer.show(louis.translate(&line, None)?)?,
        }
        let frame = buffer.frame(0);
        let dots: String = frame
            .cells
            .iter()
            .filter_map(|&v| char::from_u32(0x2800 + u32::from(v)))
            .collect();
        println!("{dots}");
        println!("{:02x?}", frame.cells);
    }
    Ok(())
}
