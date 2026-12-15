//! The instructions each construct emits.

use super::Builder;
use crate::instruction::{Instruction, OperandId};
use crate::opcode::Comparison;

fn instructions(builder: Builder) -> Vec<Instruction> {
    builder
        .finish()
        .emitted()
        .iter()
        .map(|emitted| emitted.instruction.clone())
        .collect()
}

#[test]
fn constants_come_first_and_are_shared() {
    let mut b = Builder::new();
    let a = b.new_int(7);
    let one = b.int(1);
    b.add_assign(a, one);
    let again = b.int(1);
    assert_eq!(one.id(), again.id());
    b.add_assign(a, again);
    assert_eq!(
        instructions(b),
        vec![
            Instruction::NewInt {
                result: OperandId(2),
                value: 1
            },
            Instruction::NewInt {
                result: OperandId(1),
                value: 7
            },
            Instruction::Add {
                target: OperandId(1),
                value: OperandId(2)
            },
            Instruction::Add {
                target: OperandId(1),
                value: OperandId(2)
            },
            Instruction::Halt,
        ]
    );
}

#[test]
fn if_jumps_past_its_body() {
    let mut b = Builder::new();
    let condition = b.new_bool(true);
    let x = b.new_int(0);
    b.if_(condition, |b| {
        let one = b.new_int(1);
        b.set(x, one);
    });
    let program = instructions(b);
    // NewBool, NewInt, ForkIfFalse, NewInt, Set, Halt.
    assert_eq!(
        program[2],
        Instruction::ForkIfFalse {
            condition: OperandId(1),
            offset: 3
        }
    );
    assert_eq!(program[5], Instruction::Halt);
}

#[test]
fn if_else_skips_the_other_branch() {
    let mut b = Builder::new();
    let condition = b.new_bool(true);
    let x = b.new_int(0);
    b.if_else(
        condition,
        |b| {
            let one = b.new_int(1);
            b.set(x, one);
        },
        |b| {
            let two = b.new_int(2);
            b.set(x, two);
        },
    );
    let program = instructions(b);
    // 0 NewBool, 1 NewInt, 2 ForkIfFalse, 3 NewInt, 4 Set, 5 Fork,
    // 6 NewInt, 7 Set, 8 Halt.
    assert_eq!(
        program[2],
        Instruction::ForkIfFalse {
            condition: OperandId(1),
            offset: 4
        }
    );
    assert_eq!(program[5], Instruction::Fork { offset: 3 });
    assert_eq!(program[8], Instruction::Halt);
}

#[test]
fn while_loops_back_to_its_condition_and_breaks_past_its_end() {
    let mut b = Builder::new();
    let count = b.new_int(0);
    let limit = b.new_int(3);
    b.while_(
        |b| b.compare(count, limit, Comparison::LessThan),
        |b| {
            let flag = b.new_bool(false);
            b.if_(flag, Builder::break_loop);
            let one = b.new_int(1);
            b.add_assign(count, one);
        },
    );
    let program = instructions(b);
    // 0 NewInt, 1 NewInt, 2 NewLoopBlock, 3 Compare, 4 ForkIfFalse,
    // 5 NewBool, 6 ForkIfFalse, 7 BreakLoop, 8 NewInt, 9 Add,
    // 10 ContinueLoop, 11 EndLoopBlock, 12 Halt.
    assert_eq!(
        program[2],
        Instruction::NewLoopBlock {
            break_offset: 10,
            continue_offset: 1
        }
    );
    assert_eq!(
        program[4],
        Instruction::ForkIfFalse {
            condition: OperandId(3),
            offset: 7
        }
    );
    assert_eq!(
        program[6],
        Instruction::ForkIfFalse {
            condition: OperandId(4),
            offset: 2
        }
    );
    assert_eq!(program[7], Instruction::BreakLoop);
    assert_eq!(program[10], Instruction::ContinueLoop);
    assert_eq!(program[11], Instruction::EndLoopBlock);
    assert_eq!(program[12], Instruction::Halt);
}

#[test]
fn try_catch_jumps_to_its_handler_and_resets_the_status() {
    let mut b = Builder::new();
    let x = b.new_int(0);
    let caught = b.new_int(0);
    b.try_catch(
        |b| {
            let one = b.new_int(1);
            b.set(x, one);
        },
        |b, status| b.set(caught, status),
    );
    // Registers are numbered as they are made: x 1, caught 2, the body's
    // one 3, the status 4, and the shared zero constant 5, which is
    // emitted first. The try block's handler starts at the status read;
    // the fork after the body skips the handler.
    assert_eq!(
        instructions(b),
        vec![
            Instruction::NewInt {
                result: OperandId(5),
                value: 0
            },
            Instruction::NewInt {
                result: OperandId(1),
                value: 0
            },
            Instruction::NewInt {
                result: OperandId(2),
                value: 0
            },
            Instruction::NewTryBlock { catch_offset: 5 },
            Instruction::NewInt {
                result: OperandId(3),
                value: 1
            },
            Instruction::Set {
                target: OperandId(1),
                value: OperandId(3)
            },
            Instruction::EndTryBlock,
            Instruction::Fork { offset: 4 },
            Instruction::GetOperationStatus {
                result: OperandId(4)
            },
            Instruction::SetOperationStatus {
                status: OperandId(5)
            },
            Instruction::Set {
                target: OperandId(2),
                value: OperandId(4)
            },
            Instruction::Halt,
        ]
    );
}

#[test]
fn each_instruction_records_the_line_that_emitted_it() {
    let mut b = Builder::new();
    let line = line!() + 1;
    let x = b.new_int(0);
    let one = b.int(1);
    b.add_assign(x, one);
    let operation = b.finish();
    // The constant first, then the variable, then the add.
    let lines: Vec<u32> = operation
        .emitted()
        .iter()
        .map(|emitted| emitted.location.line())
        .collect();
    assert_eq!(&lines[..3], &[line + 1, line, line + 2]);
    assert!(
        operation
            .location(0)
            .is_some_and(|location| location.file().ends_with("tests.rs"))
    );
}

#[test]
#[should_panic(expected = "break_loop outside a loop")]
fn break_outside_a_loop_is_a_mistake() {
    let mut b = Builder::new();
    b.break_loop();
}
