#pragma once

// The C++ half of Verbatim's GUI: the functions Rust calls through the cxx
// bridge (crates/verbatim-gui/src/bridge.rs). The shared structs they take
// are defined by the generated bridge header, which includes this one first,
// so they are only declared here.

#include <cstddef>
#include <cstdint>

#include "rust/cxx.h"

namespace verbatim_gui {

struct GuiCore;
struct Pages;
struct ShellText;
struct SettingsDialog;
struct PagesDialog;
struct SelectDialog;
struct FailureBox;
struct ListDialog;
struct SynthesizerSwitch;
enum class DialogKind : std::uint8_t;
enum class PopAt : std::uint8_t;
enum class GuiThrow : std::uint8_t;

std::int32_t run_event_loop(const GuiCore& core, const ShellText& text);
void wake_event_loop();

std::size_t frame_handle();
void show_frame();
void hide_frame();
bool pop_menu(PopAt at);

void open_pages_dialog(const PagesDialog& dialog);
void open_select_dialog(const SelectDialog& dialog);
void refresh_dialog();
void rebuild_own_controls();
void focus_categories();
void close_dialog(DialogKind dialog);
void show_failure(const FailureBox& failure);
bool ask_question(rust::Str title, rust::Str text);
void open_settings_dialog(const SettingsDialog& dialog);
void open_list_dialog(const ListDialog& dialog);
std::size_t dialog_handle(DialogKind dialog);
void raise_dialog(DialogKind dialog);
void focus_dialog(DialogKind dialog);
void synthesizer_switched(const SynthesizerSwitch& outcome);
void show_message(rust::Str title, rust::Str text);
std::size_t raise_message_boxes();
void set_speech_control(std::uint32_t generation, std::size_t control, std::int32_t value);

void shut_down();

void throw_in_gui(GuiThrow at);

} // namespace verbatim_gui
