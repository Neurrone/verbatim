#pragma once

// The C++ half of Verbatim's GUI: the functions Rust calls through the cxx
// bridge (crates/verbatim-gui/src/bridge.rs). The shared structs they take
// are defined by the generated bridge header, which includes this one first,
// so they are only declared here.

#include <cstddef>
#include <cstdint>
#include <functional>
#include <utility>

#include "rust/cxx.h"

namespace verbatim_gui {

struct GuiCore;
struct ShellText;
struct PagesDialog;
struct SelectDialog;
struct FailureBox;
enum class PopAt : std::uint8_t;
enum class GuiThrow : std::uint8_t;
struct BoxRead;

// What a handler does that may move the focus, which it hands to Rust to run as a
// recorded call (GuiCore::move_focus).
class FocusAct {
public:
    explicit FocusAct(std::function<void()> act) : act_(std::move(act)) {}
    void run() const { act_(); }

private:
    std::function<void()> act_;
};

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
void close_settings();
void close_select();
void show_failure(const FailureBox& failure);
bool ask_question(rust::Str title, rust::Str text);
std::size_t front_dialog_handle();
void raise_front_dialog();
void focus_front_dialog();
std::size_t raise_message_boxes();

void shut_down();

void throw_in_gui(GuiThrow at);
rust::Vec<BoxRead> read_check_box();

} // namespace verbatim_gui
