;; The guest: a component whose one export takes a focus event and a number
;; of reads to make, and answers with the name changed. It walks all the text
;; it is given, so the text is really used. Everything it allocates in a call
;; is given back once its answer has been taken.
(component
  (import "read" (func $read (param "node" u32) (param "property" string) (result string)))

  ;; 17 pages, 1.06 MiB: what a Rust guest starts with, from its 1 MiB stack.
  (core module $mem
    (memory (export "memory") 17)
    (global $next (mut i32) (i32.const 1024))
    (func (export "realloc") (param $old i32) (param $old_size i32) (param $align i32) (param $size i32) (result i32)
      (local $at i32)
      (local.set $at
        (i32.and
          (i32.add (global.get $next) (i32.sub (local.get $align) (i32.const 1)))
          (i32.sub (i32.const 0) (local.get $align))))
      (global.set $next (i32.add (local.get $at) (local.get $size)))
      (if (local.get $old_size)
        (then
          (memory.copy (local.get $at) (local.get $old)
            (select (local.get $old_size) (local.get $size)
              (i32.lt_u (local.get $old_size) (local.get $size))))))
      (local.get $at))
    (func (export "reset") (global.set $next (i32.const 1024))))

  (core module $main
    (import "mem" "memory" (memory 1))
    (import "mem" "realloc" (func $alloc (param i32 i32 i32 i32) (result i32)))
    (import "mem" "reset" (func $reset))
    (import "host" "read" (func $read (param i32 i32 i32 i32)))
    (data (i32.const 16) "name")
    (data (i32.const 32) ", changed")

    ;; Adds up the bytes of one text.
    (func $sum (param $at i32) (param $length i32) (result i32)
      (local $total i32)
      (block $done
        (loop $next
          (br_if $done (i32.eqz (local.get $length)))
          (local.set $total (i32.add (local.get $total) (i32.load8_u (local.get $at))))
          (local.set $at (i32.add (local.get $at) (i32.const 1)))
          (local.set $length (i32.sub (local.get $length) (i32.const 1)))
          (br $next)))
      (local.get $total))

    ;; Adds up a list's texts, each a pointer and a length.
    (func $sum_all (param $at i32) (param $count i32) (result i32)
      (local $total i32)
      (block $done
        (loop $next
          (br_if $done (i32.eqz (local.get $count)))
          (local.set $total (i32.add (local.get $total)
            (call $sum (i32.load (local.get $at)) (i32.load offset=4 (local.get $at)))))
          (local.set $at (i32.add (local.get $at) (i32.const 8)))
          (local.set $count (i32.sub (local.get $count) (i32.const 1)))
          (br $next)))
      (local.get $total))

    (func (export "on-event")
      (param $role i32) (param $role_length i32)
      (param $states i32) (param $state_count i32)
      (param $name i32) (param $name_length i32)
      (param $class i32) (param $class_length i32)
      (param $ancestors i32) (param $ancestor_count i32)
      (param $reads i32)
      (result i32)
      (local $answer i32)
      (i32.store (i32.const 64)
        (i32.add
          (i32.add
            (call $sum (local.get $role) (local.get $role_length))
            (call $sum (local.get $class) (local.get $class_length)))
          (i32.add
            (call $sum_all (local.get $states) (local.get $state_count))
            ;; Each ancestor is three texts.
            (call $sum_all (local.get $ancestors)
              (i32.mul (local.get $ancestor_count) (i32.const 3))))))
      ;; Each read's answer, a text, takes the name's place.
      (block $done
        (loop $next
          (br_if $done (i32.eqz (local.get $reads)))
          (call $read (local.get $reads) (i32.const 16) (i32.const 4) (i32.const 48))
          (local.set $name (i32.load (i32.const 48)))
          (local.set $name_length (i32.load (i32.const 52)))
          (local.set $reads (i32.sub (local.get $reads) (i32.const 1)))
          (br $next)))
      (local.set $answer
        (call $alloc (i32.const 0) (i32.const 0) (i32.const 1)
          (i32.add (local.get $name_length) (i32.const 9))))
      (memory.copy (local.get $answer) (local.get $name) (local.get $name_length))
      (memory.copy (i32.add (local.get $answer) (local.get $name_length))
        (i32.const 32) (i32.const 9))
      (i32.store (i32.const 56) (local.get $answer))
      (i32.store (i32.const 60) (i32.add (local.get $name_length) (i32.const 9)))
      (i32.const 56))

    (func (export "post") (param i32) (call $reset))
    ;;PADDING;;
  )

  (core instance $m (instantiate $mem))
  (core func $read_low
    (canon lower (func $read) (memory (core memory $m "memory")) (realloc (core func $m "realloc"))))
  (core instance $i (instantiate $main
    (with "mem" (instance $m))
    (with "host" (instance (export "read" (func $read_low))))))
  (func (export "on-event")
    (param "role" string) (param "states" (list string))
    (param "name" string) (param "class" string)
    (param "ancestors" (list (tuple string string string)))
    (param "reads" u32)
    (result string)
    (canon lift (core func $i "on-event")
      (memory (core memory $m "memory")) (realloc (core func $m "realloc"))
      (post-return (core func $i "post")))))
