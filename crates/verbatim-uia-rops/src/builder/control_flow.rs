//! Branches, loops, and the catching of an error.
//!
//! Ported in design from NVDA's `source/UIAHandler/_remoteOps/remoteAPI.py`
//! (copyright NV Access Limited and contributors, GPL version 2 or later,
//! used here under GPL-3.0-or-later).

use super::kind::{Bool, Int};
use super::{Builder, Reg, offset};
use crate::instruction::Instruction;

impl Builder {
    // Control flow.

    /// Emits `body`, run when `condition` is true, and gives back what
    /// building it gave, such as the registers it made.
    #[track_caller]
    pub fn if_<T>(&mut self, condition: Reg<Bool>, body: impl FnOnce(&mut Self) -> T) -> T {
        let section = self.begin(1);
        let built = body(self);
        let body = self.end(section);
        self.emit(Instruction::ForkIfFalse {
            condition: condition.id,
            offset: offset([&body], 1),
        });
        self.main.extend(body);
        built
    }

    /// Emits `then`, run when `condition` is true, and `otherwise`, run
    /// when it is false, and gives back what building each gave.
    #[track_caller]
    pub fn if_else<T, U>(
        &mut self,
        condition: Reg<Bool>,
        then: impl FnOnce(&mut Self) -> T,
        otherwise: impl FnOnce(&mut Self) -> U,
    ) -> (T, U) {
        let section = self.begin(1);
        let then_built = then(self);
        let then = self.end(section);
        let section = self.begin(then.len().saturating_add(2));
        let otherwise_built = otherwise(self);
        let otherwise = self.end(section);
        self.emit(Instruction::ForkIfFalse {
            condition: condition.id,
            offset: offset([&then], 2),
        });
        let skip = offset([&otherwise], 1);
        self.main.extend(then);
        self.emit(Instruction::Fork { offset: skip });
        self.main.extend(otherwise);
        (then_built, otherwise_built)
    }

    /// Emits a loop that evaluates `condition` before each pass and runs
    /// `body` while it is true. `condition` emits the instructions that
    /// compute the boolean, so they run on every pass. Inside `body`,
    /// [`Builder::break_loop`] and [`Builder::continue_loop`] apply to this
    /// loop.
    #[track_caller]
    pub fn while_(
        &mut self,
        condition: impl FnOnce(&mut Self) -> Reg<Bool>,
        body: impl FnOnce(&mut Self),
    ) {
        // NVDA's layout: the loop block's continue target is the
        // condition, just after it; a false condition jumps to the end of
        // the loop block, and its break target is just past that.
        let section = self.begin(1);
        let condition = condition(self);
        let tested = self.end(section);
        let section = self.begin(tested.len().saturating_add(2));
        self.loop_depth = self.loop_depth.saturating_add(1);
        body(self);
        self.loop_depth = self.loop_depth.saturating_sub(1);
        let body = self.end(section);
        self.emit(Instruction::NewLoopBlock {
            break_offset: offset([&tested, &body], 4),
            continue_offset: 1,
        });
        self.main.extend(tested);
        self.emit(Instruction::ForkIfFalse {
            condition: condition.id,
            offset: offset([&body], 2),
        });
        self.main.extend(body);
        self.emit(Instruction::ContinueLoop);
        self.emit(Instruction::EndLoopBlock);
    }

    /// Leaves the innermost loop.
    ///
    /// # Panics
    ///
    /// When emitted outside a loop's body, a mistake in the program.
    #[track_caller]
    pub fn break_loop(&mut self) {
        assert!(self.loop_depth > 0, "break_loop outside a loop");
        self.emit(Instruction::BreakLoop);
    }

    /// Goes back to the innermost loop's condition.
    ///
    /// # Panics
    ///
    /// When emitted outside a loop's body, a mistake in the program.
    #[track_caller]
    pub fn continue_loop(&mut self) {
        assert!(self.loop_depth > 0, "continue_loop outside a loop");
        self.emit(Instruction::ContinueLoop);
    }

    /// Emits `body`, and `catch`, run instead of the rest of `body` when an
    /// instruction in it fails. `catch` is given the failure's status,
    /// after which the operation's status is reset to zero, as NVDA's catch
    /// blocks do.
    #[track_caller]
    pub fn try_catch(
        &mut self,
        body: impl FnOnce(&mut Self),
        catch: impl FnOnce(&mut Self, Reg<Int>),
    ) {
        let section = self.begin(1);
        body(self);
        let body = self.end(section);
        let section = self.begin(body.len().saturating_add(3));
        let status = self.get_operation_status();
        let zero = self.int(0);
        self.set_operation_status(zero);
        catch(self, status);
        let caught = self.end(section);
        self.emit(Instruction::NewTryBlock {
            catch_offset: offset([&body], 3),
        });
        self.main.extend(body);
        self.emit(Instruction::EndTryBlock);
        self.emit(Instruction::Fork {
            offset: offset([&caught], 1),
        });
        self.main.extend(caught);
    }

    /// Ends the run here.
    #[track_caller]
    pub fn halt(&mut self) {
        self.emit(Instruction::Halt);
    }
}
