//! The stacks of the waits and the samples, each frame named.

use std::collections::HashSet;

use crate::collect::{FRAMES, KERNEL_SPACE, u32_at};
use crate::{ThreadKey, Waits, server, symbols, u64_at};

impl Waits {
    /// Whether `thread` is one `target` names: a thread of that name in
    /// any process, or, for `<process.exe>:<name>`, one of that name in a
    /// process of that image, an empty name meaning a thread with none,
    /// and `<process.exe>:#<thread id>` the thread of that id.
    pub(super) fn targets(&self, thread: ThreadKey, target: &str) -> bool {
        let name = self.names.get(&thread);
        match target.split_once(':') {
            Some((image, wanted)) => {
                let in_image = self
                    .process_of
                    .get(&thread)
                    .and_then(|process| self.images.get(process))
                    .is_some_and(|known| known.eq_ignore_ascii_case(image));
                in_image
                    && match (wanted.strip_prefix('#'), name) {
                        (Some(id), _) => id.parse() == Ok(thread.0),
                        (None, _) if wanted == "*" => true,
                        (None, Some(name)) => name == wanted,
                        (None, None) => wanted.is_empty(),
                    }
            }
            None => name.is_some_and(|name| name == target),
        }
    }

    /// A readying's stack: the process and thread it was taken in at
    /// offsets 8 and 12, then the return addresses from 16, named when
    /// the stacks are reported.
    pub(super) fn stack(&mut self, data: &[u8]) {
        let process = u32_at(data, 8).unwrap_or(0);
        let addresses: Vec<u64> = (16..data.len())
            .step_by(8)
            .filter_map(|offset| u64_at(data, offset))
            .take(FRAMES)
            .collect();
        *self.stacks.entry((process, addresses)).or_default() += 1;
    }

    /// A CPU sample: counted, with the module it was running in, when its
    /// thread is the one asked for; its stack follows.
    pub(super) fn sample(&mut self, data: &[u8], time: i64) {
        let (Some(address), Some(id)) = (u64_at(data, 0), u32_at(data, 8)) else {
            return;
        };
        let thread = self.key(id);
        if !self
            .sample_target
            .as_ref()
            .is_some_and(|target| self.targets(thread, target))
            || !self.in_window(time, time)
        {
            return;
        }
        self.sample_time.insert(id, time);
        let process = self.process_of.get(&thread).copied().unwrap_or(0);
        let module = self.module(process, address);
        self.samples += 1;
        *self.sampled_in.entry(module).or_default() += 1;
        self.sample_pending.insert(id);
    }

    /// A collected sample's stack: each module on it counted once.
    pub(super) fn sample_stack(&mut self, data: &[u8]) {
        let process = u32_at(data, 8).unwrap_or(0);
        let addresses: Vec<u64> = (16..data.len())
            .step_by(8)
            .filter_map(|offset| u64_at(data, offset))
            .collect();
        let modules: HashSet<String> = addresses
            .iter()
            .map(|&address| self.module(process, address))
            .collect();
        // A sample taken in the kernel walks its kernel part with its
        // event, and the user part, when there is one, later, as a walk of
        // the same thread and event time.
        let kernel_only = addresses.iter().all(|&address| address >= KERNEL_SPACE);
        self.sample_stacks.push((process, addresses));
        let thread = u32_at(data, 12).unwrap_or(0);
        if kernel_only {
            let walked = (thread, u64_at(data, 0).unwrap_or(0));
            self.sample_user_part
                .insert(walked, self.sample_stacks.len() - 1);
        }
        let taken = self.sample_time.remove(&thread).unwrap_or(0);
        self.sample_taken.push((taken, self.key(thread)));
        for module in modules {
            *self.sampled_under.entry(module).or_default() += 1;
        }
    }

    /// The user part of collected sample `index`'s walk: added to its
    /// stack, each module on it counted once.
    pub(super) fn sample_user_stack(&mut self, index: usize, data: &[u8]) {
        let process = u32_at(data, 8).unwrap_or(0);
        let addresses: Vec<u64> = (16..data.len())
            .step_by(8)
            .filter_map(|offset| u64_at(data, offset))
            .collect();
        let modules: HashSet<String> = addresses
            .iter()
            .map(|&address| self.module(process, address))
            .collect();
        for module in modules {
            *self.sampled_under.entry(module).or_default() += 1;
        }
        self.sample_stacks[index].1.extend(addresses);
    }

    /// The image holding `address`, in `process` or the kernel.
    fn image_at(&self, process: u32, address: u64) -> Option<&(u64, u64, String)> {
        self.owned_image_at(process, address)
            .map(|(_, image)| image)
    }

    /// The image holding `address`, with the process it was loaded in:
    /// `process`, or 0 for the kernel's.
    fn owned_image_at(&self, process: u32, address: u64) -> Option<(u32, &(u64, u64, String))> {
        [process, 0].into_iter().find_map(|owner| {
            self.modules.get(&owner)?.iter().find_map(|image| {
                let (base, size, _) = image;
                (address >= *base && address < base + size).then_some((owner, image))
            })
        })
    }

    /// `address` named as the function holding it, `module!function`, or
    /// where only a public symbol or an export is known, `module near
    /// symbol`, since the function may be another one; otherwise module and
    /// offset.
    pub(super) fn function(
        &self,
        symbols: &mut symbols::Symbols,
        process: u32,
        address: u64,
    ) -> String {
        let Some((owner, (base, size, name))) = self.owned_image_at(process, address) else {
            return format!("{address:#x}");
        };
        let named = self.paths.get(&(owner, *base)).and_then(|path| {
            let image = symbols::Image {
                base: *base,
                size: *size,
                path,
            };
            symbols.name(owner, address, &image)
        });
        named.map_or_else(
            || format!("{name}+{:#x}", address - base),
            |known| match known {
                symbols::Name::Function(function) => format!("{name}!{function}"),
                symbols::Name::Near(symbol) => format!("{name} near {symbol}"),
            },
        )
    }

    /// The name of the module holding `address`, or "?" when none does.
    fn module(&self, process: u32, address: u64) -> String {
        self.image_at(process, address)
            .map_or_else(|| "?".to_owned(), |(_, _, name)| name.clone())
    }
}

/// The symbol options, taken out of `args` from anywhere in them: the
/// folders of `--symbols <folder>` (any number of times), searched for
/// every image's PDB, and, with `--symbol-server`, the server's cache, the
/// folder of `--symbol-cache <folder>` or by default `symbols` beside the
/// build's own folder (`target\symbols`).
pub(super) fn symbol_options(args: &mut Vec<String>) -> (Vec<String>, Option<server::Server>) {
    let mut symbol_folders = Vec::new();
    while let Some(at) = args.iter().position(|arg| arg == "--symbols") {
        args.remove(at);
        if at < args.len() {
            symbol_folders.push(args.remove(at));
        }
    }
    let symbol_server = args.iter().position(|arg| arg == "--symbol-server");
    if let Some(at) = symbol_server {
        args.remove(at);
    }
    let mut symbol_cache = None;
    if let Some(at) = args.iter().position(|arg| arg == "--symbol-cache") {
        args.remove(at);
        if at < args.len() {
            symbol_cache = Some(std::path::PathBuf::from(args.remove(at)));
        }
    }
    let server = symbol_server.map(|_| {
        server::Server::new(symbol_cache.unwrap_or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|exe| Some(exe.parent()?.parent()?.join("symbols")))
                .unwrap_or_else(|| "symbols".into())
        }))
    });
    (symbol_folders, server)
}
