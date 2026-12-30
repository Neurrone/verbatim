//! What one row of [`steps!`](super::batch) becomes in this crate: the step's
//! fields, its place in [`Op`], [`Done`] and [`OpKind`], its rules, and the
//! [`Step`](super::step::Step) a job writes.

use std::num::NonZeroU8;

use verbatim_model::{FormatSet, TextMovement, TextUnit};

use super::batch::{Before, Candidates, Gives, Matcher, OpKind, Point, StepPlace, Through};
use super::properties::ReadSet;
use super::reference::ReaderRef;
use super::subject::{Slot, Subject};

/// The earlier steps that a step `S` names beside its points, each with its kind.
type Needs<S> = fn(&S) -> Vec<(StepPlace, OpKind)>;

/// What a batch must hold for a step `S`, beside its points, which its fields'
/// types name. The crate does not compile when a field's type asks for a rule
/// that is `None` here ([`Field::ASKS`]).
pub(super) struct Rules<S> {
    /// Whether its counts, depths and times are within their bounds.
    pub within: Option<fn(&S) -> bool>,
    /// The earlier steps it names beside its points.
    pub needs: Option<Needs<S>>,
    /// What of its answer a later step may name.
    pub gives: Gives,
    /// Whether it acts on the application: it begins a job of its own, so that a
    /// `Cancel` read before it is in time, it fails once its request's due has
    /// passed, and a program that runs it ends after it.
    pub acts: bool,
}

impl<S> Rules<S> {
    /// A step that only reads: nothing to bound, no earlier step but by its
    /// points, and nothing a later step may name but its points.
    pub(super) const fn reads() -> Self {
        Self {
            within: None,
            needs: None,
            gives: Gives::Nothing,
            acts: false,
        }
    }

    /// The same of a step that acts on the application.
    pub(super) const fn acts() -> Self {
        Self {
            within: None,
            needs: None,
            gives: Gives::Nothing,
            acts: true,
        }
    }

    /// Whether they hold what a field of the step asks.
    pub(super) const fn answer(&self, asks: Asks) -> bool {
        match asks {
            Asks::Nothing => true,
            Asks::Bound => self.within.is_some(),
            Asks::Steps => self.needs.is_some(),
        }
    }
}

/// Which rule a field asks its step for, by its type.
#[derive(Clone, Copy)]
pub(super) enum Asks {
    /// None: each of its values may travel.
    Nothing,
    /// [`Rules::within`]: it is a number.
    Bound,
    /// [`Rules::needs`]: it names an earlier step, and not by a point.
    Steps,
}

/// A step's rules, from its row.
pub(super) trait Ruled: Sized {
    /// Its rules.
    const RULES: Rules<Self>;
    /// The points its fields name.
    fn points(&self) -> Vec<&Point>;
}

/// A field of a step, by what its type says of the step.
pub(super) trait Field {
    /// The rule it asks for.
    const ASKS: Asks;

    /// Its points, added to `points`.
    fn name<'a>(&'a self, points: &mut Vec<&'a Point>);
}

impl Field for Point {
    const ASKS: Asks = Asks::Nothing;

    fn name<'a>(&'a self, points: &mut Vec<&'a Point>) {
        points.push(self);
    }
}

impl Field for Through {
    const ASKS: Asks = Asks::Nothing;

    fn name<'a>(&'a self, points: &mut Vec<&'a Point>) {
        points.extend([&self.start, &self.end]);
    }
}

impl<F: Field> Field for Option<F> {
    const ASKS: Asks = F::ASKS;

    fn name<'a>(&'a self, points: &mut Vec<&'a Point>) {
        if let Some(field) = self {
            field.name(points);
        }
    }
}

/// Fields that name no point, by the rule they ask for.
macro_rules! no_points {
    ($asks:ident: $($type:ident $(<$param:ident $(: $bound:ident)?>)?),+ $(,)?) => {
        $(impl $(<$param $(: $bound)?>)? Field for $type $(<$param>)? {
            const ASKS: Asks = Asks::$asks;

            fn name<'a>(&'a self, _points: &mut Vec<&'a Point>) {}
        })+
    };
}

no_points!(
    Nothing: bool, String, FormatSet, TextMovement, TextUnit, Candidates, Matcher,
    Subject<R: Slot>, ReaderRef<R>, ReadSet<R>,
);
no_points!(Bound: u8, u16, NonZeroU8);
no_points!(Steps: StepPlace, Before);

/// Implements [`Step`](super::step::Step) for a step whose answer Core takes as
/// it comes (`same`), or whose references Core then holds (`turned`). One that
/// a job writes in another form implements it `by_hand`, in
/// [`super::step`].
macro_rules! job_step {
    ($step:ident, $answer:ty, by_hand) => {};
    ($step:ident, $answer:ty, same) => {
        job_step!(@ $step, $answer, |answer, _by| answer);
    };
    ($step:ident, $answer:ty, turned $core:ty) => {
        job_step!(@ $step, $core, |answer, by| $crate::peer::reference::IntoCore::into_core(answer, by));
    };
    (@ $step:ident, $core:ty, |$done:ident, $by:ident| $take:expr) => {
        impl $crate::peer::step::sealed::Sealed for $step {}

        impl $crate::peer::step::Step for $step {
            type Answer = $core;
            type Condition = <$step as Conditioned>::Condition;
            type Kept = ();

            fn kept(&self) {}

            fn op(self, when: Option<Self::Condition>) -> Op {
                BatchStep { step: self, when }.into()
            }

            fn parse(
                done: Done,
                (): (),
                $by: &mut $crate::peer::reference::Holding<'_>,
            ) -> Result<$core, Malformed> {
                match done {
                    Done::$step($done) => Ok($take),
                    _ => Err(Malformed::Kind),
                }
            }
        }
    };
}
pub(super) use job_step;

/// Declares the steps: each one's fields, its answer, the form Core has it in
/// and its rules, and the walk kinds ([`super::walk`]) with their answers.
macro_rules! steps {
    (
        objects [$object_guard:ty] { $(
            $(#[$object_doc:meta])*
            $object:ident { $( $(#[$of_doc:meta])* $of:ident : $of_type:ty ),* $(,)? }
                => $object_answer:ty [$($object_core:tt)+] : $object_rules:expr
        ),+ $(,)? }
        text [$text_guard:ty] { $(
            $(#[$text_doc:meta])*
            $text:ident { $( $(#[$tf_doc:meta])* $tf:ident : $tf_type:ty ),* $(,)? }
                => $text_answer:ty [$($text_core:tt)+] : $text_rules:expr
        ),+ $(,)? }
        walks { $( $(#[$walk_doc:meta])* $walk:ident => $walked:ty ),+ $(,)? }
    ) => {
        steps!(@fields [$object_guard] $( $(#[$object_doc])* $object { $( $(#[$of_doc])* $of: $of_type, )* } => $object_answer [$($object_core)+] : $object_rules, )+);
        steps!(@fields [$text_guard] $( $(#[$text_doc])* $text { $( $(#[$tf_doc])* $tf: $tf_type, )* } => $text_answer [$($text_core)+] : $text_rules, )+);
        steps!(@travels $( [$object_guard] $object, )+ $( [$text_guard] $text, )+ $( [Condition] $walk, )+);

        /// A step's operation, with the condition its kind takes.
        #[derive(Debug, Serialize, Deserialize, NamesIds)]
        pub enum Op {
            $( $(#[$object_doc])* $object(Box<BatchStep<$object>>), )+
            $( $(#[$text_doc])* $text(Box<BatchStep<$text>>), )+
            $( $(#[$walk_doc])* $walk(Box<BatchStep<$walk>>), )+
        }

        /// The kinds of step.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum OpKind {
            $( $(#[$object_doc])* $object, )+
            $( $(#[$text_doc])* $text, )+
            $( $(#[$walk_doc])* $walk, )+
        }

        /// What a step answered, of its own kind.
        #[derive(Debug, Serialize, Deserialize, NamesIds)]
        pub enum Done {
            $( $(#[$object_doc])* $object($object_answer), )+
            $( $(#[$text_doc])* $text($text_answer), )+
            $( $(#[$walk_doc])* $walk($walked), )+
        }

        /// A step over a text.
        #[derive(Clone, Copy, Debug)]
        pub enum TextOp<'a> {
            $( $(#[$text_doc])* $text(&'a $text), )+
        }

        /// A step as code that has nothing to say of one text step sees it.
        #[derive(Clone, Copy, Debug)]
        pub enum Part<'a> {
            $( $(#[$object_doc])* $object(&'a $object), )+
            /// A step over a text.
            Text(TextOp<'a>),
            $( $(#[$walk_doc])* $walk(&'a $walk), )+
        }

        /// An answer as code that has nothing to say of a text's sees it.
        #[derive(Debug)]
        pub enum DonePart<'a> {
            $( $(#[$object_doc])* $object(&'a mut $object_answer), )+
            /// What was read of a text.
            Text,
            $( $(#[$walk_doc])* $walk(&'a mut $walked), )+
        }

        impl OpKind {
            /// Every kind, in declaration order, from the one list that
            /// declares them: the real-API matrix's step rows
            /// ([`crate::matrix`]).
            pub const ALL: &'static [OpKind] =
                &[$( OpKind::$object, )+ $( OpKind::$text, )+ $( OpKind::$walk, )+];

            /// Whether a step of the kind is over a text: those take a
            /// [`TextCondition`].
            #[must_use]
            pub const fn is_text(self) -> bool {
                matches!(self, $( Self::$text )|+)
            }

            /// Whether a step of the kind acts on the application, as its
            /// row's rules say.
            #[must_use]
            pub const fn acts(self) -> bool {
                match self {
                    $( Self::$object => <$object as Ruled>::RULES.acts, )+
                    $( Self::$text => <$text as Ruled>::RULES.acts, )+
                    // A walk only reads.
                    $( Self::$walk => false, )+
                }
            }

            /// What of its answer a later step may name.
            pub(super) const fn gives(self) -> Gives {
                match self {
                    $( Self::$object => <$object as Ruled>::RULES.gives, )+
                    $( Self::$text => <$text as Ruled>::RULES.gives, )+
                    $( Self::$walk => Gives::Nodes, )+
                }
            }
        }

        impl<'a> TextOp<'a> {
            /// Its kind.
            #[must_use]
            pub const fn kind(self) -> OpKind {
                match self { $( Self::$text(_) => OpKind::$text, )+ }
            }

            /// What its subject names.
            #[must_use]
            pub fn subject(self) -> Named<'a> {
                match self { $( Self::$text(step) => step.subject.named(), )+ }
            }
        }

        impl Op {
            /// Its kind.
            #[must_use]
            pub const fn kind(&self) -> OpKind {
                match self {
                    $( Self::$object(_) => OpKind::$object, )+
                    $( Self::$text(_) => OpKind::$text, )+
                    $( Self::$walk(_) => OpKind::$walk, )+
                }
            }

            /// When it runs.
            #[must_use]
            pub fn when(&self) -> When<'_> {
                match self {
                    $( Self::$object(step) => Guard::view(step.when.as_ref()), )+
                    $( Self::$text(step) => Guard::view(step.when.as_ref()), )+
                    $( Self::$walk(walk) => Guard::view(walk.when.as_ref()), )+
                }
            }

            /// It, every step over a text as one.
            #[must_use]
            pub fn part(&self) -> Part<'_> {
                match self {
                    $( Self::$object(step) => Part::$object(step), )+
                    $( Self::$text(step) => Part::Text(TextOp::$text(step)), )+
                    $( Self::$walk(walk) => Part::$walk(walk), )+
                }
            }

            /// Whether its counts, depths and times are within their bounds.
            pub(super) fn within_bounds(&self) -> bool {
                match self {
                    $( Self::$object(step) => <$object as Ruled>::RULES.within.is_none_or(|within| within(step)), )+
                    $( Self::$text(step) => <$text as Ruled>::RULES.within.is_none_or(|within| within(step)), )+
                    // A walk's bounds are its types' own.
                    $( Self::$walk(_) => true, )+
                }
            }

            /// The points it names.
            pub(super) fn points(&self) -> Vec<&Point> {
                match self {
                    $( Self::$object(step) => step.points(), )+
                    $( Self::$text(step) => step.points(), )+
                    $( Self::$walk(_) => Vec::new(), )+
                }
            }

            /// The earlier steps it names beside its points and its subject.
            pub(super) fn needs(&self) -> Vec<(StepPlace, OpKind)> {
                match self {
                    $( Self::$object(step) => <$object as Ruled>::RULES.needs.map(|needs| needs(step)).unwrap_or_default(), )+
                    $( Self::$text(step) => <$text as Ruled>::RULES.needs.map(|needs| needs(step)).unwrap_or_default(), )+
                    $( Self::$walk(_) => Vec::new(), )+
                }
            }
        }

        impl Done {
            /// The provider probes this answer carries.
            pub(super) fn probes(&self) -> Vec<Probe> {
                match self {
                    $( Self::$object(done) => done.probes(), )+
                    $( Self::$text(done) => done.probes(), )+
                    $( Self::$walk(done) => done.probes(), )+
                }
            }

            /// It, every answer of a text as one.
            pub fn part(&mut self) -> DonePart<'_> {
                match self {
                    $( Self::$object(done) => DonePart::$object(done), )+
                    $( Self::$text(_) => DonePart::Text, )+
                    $( Self::$walk(done) => DonePart::$walk(done), )+
                }
            }
        }

        /// The steps a job writes as they travel, and those that
        /// [`super::step`] has a form of its own for, which hides them there.
        pub(super) mod written {
            #[expect(unused_imports, reason = "a step written `by_hand` is hidden")]
            pub use super::{$($object,)+ $($text,)+};
        }
    };
    (@fields [$guard:ty] $(
        $(#[$doc:meta])*
        $step:ident { $( $(#[$field_doc:meta])* $field:ident : $type:ty, )* }
            => $answer:ty [$($core:tt)+] : $rules:expr,
    )+) => { $(
        $(#[$doc])*
        #[derive(Debug, Serialize, Deserialize, NamesIds)]
        pub struct $step {
            $( $(#[$field_doc])* pub $field: $type, )*
        }

        impl Ruled for $step {
            const RULES: Rules<Self> = $rules;

            fn points(&self) -> Vec<&Point> {
                let mut points = Vec::new();
                $( Field::name(&self.$field, &mut points); )*
                points
            }
        }

        $( const _: () = assert!(
            <$step as Ruled>::RULES.answer(<$type as Field>::ASKS),
            concat!("the rules of `", stringify!($step), "` do not say what its field `",
                stringify!($field), "` asks: `within` of a number, `needs` of an earlier step"),
        ); )*

        job_step!($step, $answer, $($core)+);
    )+ };
    (@travels $( [$guard:ty] $step:ident, )+) => { $(
        impl Conditioned for $step {
            type Condition = $guard;

            fn op(step: BatchStep<Self>) -> Op {
                Op::$step(Box::new(step))
            }
        }

        impl From<$step> for Op {
            fn from(step: $step) -> Self {
                Self::$step(BatchStep::boxed(step))
            }
        }
    )+ };
}
pub(super) use steps;
