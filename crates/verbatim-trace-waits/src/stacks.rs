//! The stacks of the waits and the samples, each frame named.

use crate::args::SymbolSources;
use crate::collect::{KERNEL_SPACE, u32_at};
use crate::{ThreadKey, Waits, server, symbols, u64_at};

/// A stack, both its parts joined.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Stack {
    pub(super) process: u32,
    /// The return addresses, innermost first.
    pub(super) addresses: Vec<u64>,
}

/// What the next stack walk on a processor is of.
#[derive(Clone, Copy, Debug)]
pub(super) enum WalkOf {
    /// The switch in that followed the long blocked wait of this index: where it waited.
    Waited(usize),
    /// The readying that ended it.
    Readied(usize),
    /// A readying `--stacks` asks for.
    Readying,
}

/// A CPU sample with its stack.
pub(super) struct Sampled {
    pub(super) taken: i64,
    pub(super) thread: ThreadKey,
    /// Its stack's index in `walks`.
    pub(super) stack: usize,
}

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

    /// Whether the trace holds a thread `target` names, whatever it did.
    pub(super) fn holds(&self, target: &str) -> bool {
        self.process_of
            .keys()
            .chain(self.names.keys())
            .any(|&thread| self.targets(thread, target))
    }

    /// A stack walk logged on `processor`: the time of its event, the process and
    /// the thread it was taken in at offsets 0, 8 and 12, then the return addresses
    /// from 16. A walk taken in the kernel comes with its event, and its user part,
    /// when there is one, later and on any processor, as a walk of the same thread
    /// and event time: it is joined to the first, or to each, since two events can
    /// have one time.
    pub(super) fn stack_walk(&mut self, processor: u16, data: &[u8]) {
        let (Some(at), Some(process), Some(thread)) =
            (u64_at(data, 0), u32_at(data, 8), u32_at(data, 12))
        else {
            return;
        };
        let addresses: Vec<u64> = (16..data.len())
            .step_by(8)
            .filter_map(|offset| u64_at(data, offset))
            .collect();
        let in_kernel = addresses.iter().all(|&address| address >= KERNEL_SPACE);
        if !in_kernel && let Some(stacks) = self.user_part_due.remove(&(thread, at)) {
            for stack in stacks {
                self.walks[stack].addresses.extend(&addresses);
            }
            return;
        }
        let stack = self.walks.len();
        match self.walk_due.remove(&processor) {
            Some(WalkOf::Waited(wait)) => {
                let wait = &mut self.long_blocks[wait];
                if thread != wait.thread.0 {
                    return;
                }
                wait.wait_stack = Some(stack);
            }
            Some(WalkOf::Readied(wait)) => self.long_blocks[wait].ready_stack = Some(stack),
            Some(WalkOf::Readying) => self.readyings.push(stack),
            None => {
                let Some(taken) = self.sample_due.remove(&thread) else {
                    return;
                };
                self.sampled.push(Sampled {
                    taken,
                    thread: self.key(thread),
                    stack,
                });
            }
        }
        if in_kernel {
            self.user_part_due
                .entry((thread, at))
                .or_default()
                .push(stack);
        }
        self.walks.push(Stack { process, addresses });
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
            || !self.in_window(Some(time), time)
        {
            return;
        }
        let process = self.process_of.get(&thread).copied().unwrap_or(0);
        let module = self.module(process, address);
        self.samples += 1;
        *self.sampled_in.entry(module).or_default() += 1;
        self.sample_due.insert(id, time);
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
    pub(super) fn module(&self, process: u32, address: u64) -> String {
        self.image_at(process, address)
            .map_or_else(|| "?".to_owned(), |(_, _, name)| name.clone())
    }
}

/// The names' sources `from` gives: PDBs that no folder is named for are kept in
/// `target\symbols`, beside the build this program is of.
pub(super) fn symbols_from(from: SymbolSources) -> symbols::Symbols {
    let server = from.server.then(|| {
        server::Server::new(from.cache.unwrap_or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|exe| Some(exe.parent()?.parent()?.join("symbols")))
                .unwrap_or_else(|| "symbols".into())
        }))
    });
    symbols::Symbols::new(from.folders, server)
}
