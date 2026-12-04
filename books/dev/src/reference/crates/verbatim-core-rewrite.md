# verbatim-core-rewrite

The rewrite's Core, built beside [verbatim-core](verbatim-core.md), whose
name it takes when that one is deleted (Claude, 2026-12-04). It holds the
machinery every feature stands on, and no feature yet: `features/probe.rs`
holds the job and the record the tests use, and goes with the first feature.
The rules and their reasons are in
[the rewrite's design](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/design.md),
"Core's state" and "Core's queue and its async rules"; this guide says where
each is kept.

## One step

`Driver::step` takes one `Input` and returns the `Effect`s for Core's shell,
in order. It does four things:

1. It takes the input, on the driver's own records alone. A key, a tell or a
   probe becomes a queue entry; a record's answer, time or speech item
   becomes a wake; the front job's answer is handed to it.
2. It fires the timers that are due.
3. It runs jobs until the front one waits for something outside Core, or none
   is left.
4. It sends each peer one `Cancel` for the requests Core stopped awaiting, an
   `Ack` where the peer's window is full, and says when Core must be woken.

A job is an async function that holds a `Cx`. Every wait sends the driver
what is wanted over a channel and leaves the function pending, so a job that
waits on anything else is found by its having sent nothing, and is ended as a
defect. `Cx::read` and `Cx::apply` run a closure over Core's records between
two polls. What the closure says, queues or asks is collected in `Turn` and
done in order once it returns, so a held view sent with a request is of the
references as the whole change left them.

## The queue

`Queue` holds the waiting line, the front entry and the jobs paused under
it. An entry carries the number of the newest key when it arrived, which
fences its speech, and its press's key if the hook held it. "Run what's pending"
moves the front onto the paused jobs and begins a round, and resumes it once
none of the round waits.

The driver gives each job a `Kind` as it joins the line, from how it arrived.
`machinery/kinds.rs` holds the kinds and what each does to the jobs already
there: which waiting jobs it replaces, none of them of the current round, which
is what was queued when the round began, and whether it ends a caret watch. The
driver knows a caret watch by its `WaitForCaret` step. The design's rule 7 gives
the whole table.

Logs and dumps say where a job waits by a `WaitPoint`: the job's name, and the
line of code that called `Cx::ask`, `Cx::run_pending` or `Cx::blocking`.

## Requests and wakes

`Links` holds one link for each generation of a peer, with the requests out
to it. A request leaves that table once, by its answer, its time running out,
a command or focus that ends a caret watch, a check, its owner dropping it or its peer
ending, and each of those hands its owner the one ending, the driver
itself included for the requests it asks.

A record holds a `Call` for a request and a `Due` for a time. Dropping either
sends its number on a channel the driver reads, which ends the request or the
timer. A follow's `Call` ends with the follow.

A follow is a request with no due time, so no check judges it. If the listener
ends the desktop's follow, Core ends the listener, which is then run again.

A change asks first and stores the ticket in a second statement, since the
ask borrows all of Core:

```rust,ignore
let call = core.call(peer, step, RecordKey::Focus);
core.focus.follow(call);
```

## Held views

Each message to a peer carries the ids of that peer's objects that Core has a
reference to. A `Generation` keeps a weak pointer to the record of each object
it brought, and the list is made from those that live as the message is sent. A
job or a record keeps an `IdRef` like any other value.

As a question is asked, the records of the objects in its steps move into the
request's `Out`, which keeps them while it is out (`links::batch`). One about an
object of an ended generation is answered "not there", unsent.

Core logs `Decision::ManyHeld` once for a generation that has more than
`links::MOST_HELD` objects held, and `Dump::held` counts them.

## Peers

A peer silent for 3 seconds is sent a `Ping`, and one silent for 6 more,
stalled, or with too many abandoned workers is ended. `Peers`, which only jobs
change, says which peers Core wants: one that ends is run again at once after
its first failure, then after a wait that doubles from 1 second to 30. Asking
for one already wanted (`Turn::serve`) does nothing, so neither a second
process is started nor the wait cut short.

## The half-second check

While a request with a window or blocking work is out, `driver/check.rs` has
the shell say which of the requests' windows are hung, and which windows are in
use (`InUse`). One check is out at a time. By its answer alone Core gives up the
running job's wait (`Driver::give_up`) and stops the requests in a newer one's
way (`Generation::free`); the rules are the design's "The front window". Both
tell the owner `Unanswered::Left`.

A withdrawn request may still be in a call, so its `Generation` keeps it in
`withdrawn` until the call is known to have returned (`Generation::returned`)
or its program exits. Which program a request is about is a `Program`, which
only an event or an outpost's role gives, so a window's process cannot stand in
for it.

## The key line

`KeyLine` keeps the keys the hook held or deferred, in order. A held key is
kept in the queue with its press's job. The key goes when the job passes it
(`Turn::pass`) or ends, or 150 milliseconds after its press whatever job is
running, with the keys behind it up to the next held one. Its drop reaches the
driver on the same channel as a dropped ticket's, and the driver reads that
channel after each poll, before it does what the job asked.

Passing a key also passes those ahead of it, which are paused jobs'; a job's end
does not. After a wait a job asks `Turn::key_state` whether its key is still held,
was sent, or was dropped by a desktop switch or a reset of the hook's line.

## Tests

`src/tests.rs` stands in for the shell and for every peer, each test naming
every step. [verbatim-sim](verbatim-sim.md) runs the same driver from a seed.
Both keep each peer's side of the protocol in `verbatim-model`'s
`fixtures::Side`, so a batch naming an id the peer has released fails
whichever test sent it.

## Values carried across a wait

Under the `sim` feature the driver keeps each read a job makes
(`machinery/reads.rs`), with its place in the code. When the job next acts
after a wait, each read is made again against Core's records. One that now
finds something else, and that the job did not make again itself, is the
defect `Defect::Carried`. `Cx::read` takes a closure that can run twice for
this reason.

`Driver::disturbing` has each "run what's pending" also run a job that
changes the records a paused job may have read
(`features::disturbances`), so a value carried across it is found in every
run. A feature whose record a job may read adds its own job there.

The check does not see what `Cx::apply` returns, and takes a later read of the
same type that finds the same value as the first one made again.
