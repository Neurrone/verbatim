// The C++ half of Verbatim's GUI: wxWidgets widgets and their wiring, and
// nothing else. Rust owns main, the event loop's lifetime, and every
// decision: which dialogs open, what a key does, what a setting change sets.
// This file builds widgets from the page models Rust hands over (the shared
// structs in crates/verbatim-gui/src/bridge.rs) and calls the opaque
// GuiCore when the user acts on the menu, the tray icon, the frame or the
// settings dialog, and the opaque Pages, which only the old app's GUI holds,
// when the user acts in that app's settings or list dialog.
//
// Threading: everything here runs on the GUI thread, except
// wake_event_loop, which any thread may call. It posts kWakeMessage to the
// hidden frame, whose window procedure calls GuiCore::drain, guarded by a
// mutex and the frame's handle, which shut_down and OnExit clear, so a wake
// after the loop has ended does nothing. A posted window message, not
// wxApp::CallAfter: every modal loop on the thread dispatches it, the
// native ones too (a tracked menu, a message or file box), whereas
// CallAfter only sets an event object that wxWidgets' own loop waits on, so
// inside a native loop its call waited for some other message to arrive.
//
// Reentrancy: popping the menu and showing the Select Synthesizer dialog
// run nested event loops, inside which Rust may be called again (a menu
// choice, a drained command). Rust takes care never to hold a borrow across
// a call into this file; here, state is re-read after every nested loop.
//
// Encoding: narrow string literals stay ASCII. Text from Rust is UTF-8 and
// always goes through Text(), never through wxString's narrow constructor,
// which would read it in the ANSI code page.

#include <wx/wx.h>
#include <wx/access.h>
#include <wx/evtloop.h>
#include <wx/filedlg.h>
#include <wx/listctrl.h>
#include <wx/spinctrl.h>
#include <wx/taskbar.h>
#include <wx/textdlg.h>
#include <wx/treectrl.h>
#include <wx/msw/private.h>
#include <wx/msw/wrapcctl.h>

#include <chrono>
#include <cstddef>
#include <cstdlib>
#include <cstdint>
#include <cwchar>
#include <exception>
#include <functional>
#include <map>
#include <mutex>
#include <optional>
#include <stdexcept>
#include <string>
#include <vector>

#include "verbatim-gui/cpp/gui.h"
#include "verbatim-gui/src/bridge.rs.h"

namespace verbatim_gui {
namespace {

wxString Text(const rust::String& text) {
    return wxString::FromUTF8(text.data(), text.size());
}

// Text for Rust: UTF-8, kept alive by the caller while Rust reads it.
std::string Utf8(const wxString& text) {
    const wxScopedCharBuffer utf8 = text.utf8_str();
    return std::string(utf8.data(), utf8.length());
}

rust::Str Str(const std::string& utf8) {
    return rust::Str(utf8.data(), utf8.size());
}

// Menu item ids, above wxWidgets' own range so they never collide with it.
constexpr int kMenuSettings = wxID_HIGHEST + 1001;
constexpr int kMenuExit = wxID_HIGHEST + 1002;

// The message wake_event_loop posts to the hidden frame. WM_APP's range is
// the application's own, and wxWidgets posts nothing in it to a frame.
constexpr UINT kWakeMessage = WM_APP + 1;

// A Yes/No question in a native message box, while it is shown: the
// window it is owned by and its title, by which shutdown finds it.
struct NativeQuestion {
    HWND owner;
    wxString title;
};

class CategoriesDialog;
class SelectDialogWindow;
class ListDialogWindow;

// The GUI's widgets, alive for one run of the event loop.
struct Shell {
    explicit Shell(const GuiCore& core_, const ShellText& text)
        : core(core_), title(Text(text.title)), tooltip(Text(text.tooltip)) {
        for (const MenuItem& item : text.items) {
            items.emplace_back(item.choice, Text(item.label));
        }
    }

    const GuiCore& core;
    wxString title;
    wxString tooltip;
    // The menu's items, in order, as Rust gave them.
    std::vector<std::pair<MenuChoice, wxString>> items;
    // The hidden main frame: the dialogs' parent and the single-instance
    // rendezvous window, found by its title.
    wxFrame* frame = nullptr;
    wxTaskBarIcon* tray = nullptr;
    // The menu Verbatim+V pops from the frame.
    wxMenu* menu = nullptr;
    // The settings dialog, Core's or the old app's.
    CategoriesDialog* settings = nullptr;
    ListDialogWindow* list = nullptr;
    SelectDialogWindow* select = nullptr;
    // The Select Synthesizer dialog while it runs modally.
    wxDialog* modal = nullptr;
    // The Select Synthesizer dialog's line saying a switch is under way,
    // while that dialog is open.
    wxStaticText* picker_status = nullptr;
    // The question AskYesNo has up, if any.
    const NativeQuestion* question = nullptr;
    // The windows of the message boxes show_message has up, oldest first.
    std::vector<HWND> message_boxes;
    bool shutting_down = false;
};

// GUI thread only. Set for the duration of run_event_loop.
Shell* g_shell = nullptr;

// The pages the open settings or list dialog calls, which GuiCore holds
// for the old app's GUI alone; a call with no GUI running, or in the GUI
// that runs for Core, is a logic bug, which must not leave Verbatim running.
const Pages& OpenPages() {
    if (g_shell == nullptr) {
        std::abort();
    }
    return g_shell->core.pages();
}

// Guards g_wake_window, which wake_event_loop reads from any thread.
std::mutex g_wake_mutex;
// The hidden frame's window while drained commands are wanted: set once the
// frame exists, cleared before it is destroyed, so a wake never reaches a
// destroyed window or one that reused its handle.
HWND g_wake_window = nullptr;

void SetWakeWindow(HWND window) {
    std::lock_guard<std::mutex> lock(g_wake_mutex);
    g_wake_window = window;
}

// The hidden frame: drains Rust's channel on every wake, whichever loop
// dispatched it.
class HiddenFrame : public wxFrame {
public:
    using wxFrame::wxFrame;

    WXLRESULT MSWWindowProc(WXUINT message, WXWPARAM wParam, WXLPARAM lParam) override {
        if (message == kWakeMessage) {
            if (g_shell != nullptr) {
                g_shell->core.drain();
            }
            return 0;
        }
        return wxFrame::MSWWindowProc(message, wParam, lParam);
    }
};

// Whether `window` is a system dialog: of class #32770 and not a window
// wxWidgets owns.
bool IsSystemDialog(HWND window) {
    wchar_t name[16];
    return ::GetClassNameW(window, name, 16) != 0 && std::wcscmp(name, L"#32770") == 0 &&
           wxFindWinFromHandle(window) == nullptr;
}

// The hook a message box's guard sets on its own thread while the box is
// made, to learn the box's window, which wxMessageBox does not give.
HHOOK g_message_box_hook = nullptr;

LRESULT CALLBACK RecordMessageBox(int code, WPARAM wParam, LPARAM lParam) {
    HWND window = reinterpret_cast<HWND>(wParam);
    if (code == HCBT_ACTIVATE && g_shell != nullptr && IsSystemDialog(window)) {
        g_shell->message_boxes.push_back(window);
        ::UnhookWindowsHookEx(g_message_box_hook);
        g_message_box_hook = nullptr;
    }
    return ::CallNextHookEx(nullptr, code, wParam, lParam);
}

// The guard every native modal box (a message box, a task dialog, the
// system's file dialog) is shown inside, so none escapes Rust's count. It
// tells Rust the box titled `title` is about to show, and, as it goes out
// of scope, how long it took to return, timed on the steady clock: its
// modal loop runs inside Windows, so a stall of the GUI thread around it
// shows only here. Rust counts it in its lifecycle while the guard holds
// the BoxShown Rust returned, which it hands back at the box's return: the
// lifecycle refuses the settings dialog and Exit while one is up, as NVDA
// does for every box it shows modally, and hides the frame on its return
// when nothing needs it.
// Its window is recorded, from its first activation until it returns, for
// a refusal to raise and focus; a box shown from inside this one's loop
// has dropped its own window by the time this one returns.
class NativeModal {
public:
    explicit NativeModal(const wxString& title)
        : title_(Utf8(title)), since_(std::chrono::steady_clock::now()) {
        if (g_shell == nullptr) {
            return;
        }
        boxes_before_ = g_shell->message_boxes.size();
        if (g_message_box_hook == nullptr) {
            g_message_box_hook =
                ::SetWindowsHookExW(WH_CBT, RecordMessageBox, nullptr, ::GetCurrentThreadId());
        }
        shown_.emplace(g_shell->core.native_modal_shown(title_));
    }
    ~NativeModal() {
        if (g_message_box_hook != nullptr) {
            ::UnhookWindowsHookEx(g_message_box_hook);
            g_message_box_hook = nullptr;
        }
        // Without the shell, the BoxShown, if any, is dropped with the
        // guard, which releases its count.
        if (g_shell == nullptr || !shown_) {
            return;
        }
        g_shell->message_boxes.resize(boxes_before_);
        const auto elapsed = std::chrono::steady_clock::now() - since_;
        g_shell->core.native_modal_returned(
            std::move(*shown_), title_,
            static_cast<std::uint64_t>(
                std::chrono::duration_cast<std::chrono::microseconds>(elapsed).count()));
    }
    NativeModal(const NativeModal&) = delete;
    NativeModal& operator=(const NativeModal&) = delete;

private:
    std::string title_;
    std::chrono::steady_clock::time_point since_;
    std::size_t boxes_before_ = 0;
    // What Rust returned as the box showed, handed back at its return.
    std::optional<rust::Box<BoxShown>> shown_;
};

// Ends the native modal loops on the GUI thread, which EndModal cannot: the
// tracked menu, with EndMenu, and every system dialog, a top-level window
// of class #32770 that wxWidgets does not own (every wxDialog is a #32770
// too, and is left to EndModal and Destroy). A system dialog is ended by a
// means it honours:
// - a question of AskYesNo, a task dialog with Yes and No buttons and no
//   Cancel, which ignores WM_CLOSE (TASKDIALOGCONFIG's
//   TDF_ALLOW_DIALOG_CANCELLATION, which wxWidgets 3.3.3 never sets), by
//   clicking No with TDM_CLICK_BUTTON;
// - the rest, by WM_CLOSE, which each takes as Cancel: an OK-only message
//   box, a task dialog that wxWidgets gives a Cancel button labelled OK for
//   that reason (msgdlg.cpp, MSWCommonTaskDialogInit), and the file dialog.
void EndNativeModalLoops() {
    ::EndMenu();
    ::EnumThreadWindows(
        ::GetCurrentThreadId(),
        [](HWND window, LPARAM) -> BOOL {
            if (!IsSystemDialog(window)) {
                return TRUE;
            }
            const NativeQuestion* question = g_shell->question;
            if (question != nullptr && ::GetWindow(window, GW_OWNER) == question->owner &&
                wxGetWindowText(window) == question->title) {
                ::PostMessageW(window, TDM_CLICK_BUTTON, IDNO, 0);
            } else {
                ::PostMessageW(window, WM_CLOSE, 0, 0);
            }
            return TRUE;
        },
        0);
}

// Asks a question with Yes and No in a native message box over `parent`, with
// `style` its icon and its default button. True for Yes. Shutdown ends it by
// clicking No (EndNativeModalLoops), so the caller checks for shutdown once it
// has returned.
bool AskYesNo(wxWindow* parent, const wxString& title, const wxString& text, long style) {
    wxMessageDialog ask(parent, text, title, wxYES_NO | style);
    // Its owner as wxWidgets gives it to the task dialog (msgdlg.cpp,
    // MSWCommonTaskDialogInit).
    wxWindow* const owner = ask.GetParentForModalDialog();
    const NativeQuestion question{owner != nullptr ? GetHwndOf(owner) : nullptr, ask.GetCaption()};
    g_shell->question = &question;
    int answer = wxID_NO;
    {
        const NativeModal box(ask.GetCaption());
        answer = ask.ShowModal();
    }
    g_shell->question = nullptr;
    return answer == wxID_YES;
}

// The Verbatim menu: Rust's items in order, with a separator before Exit
// when another item precedes it.
wxMenu* BuildMenu() {
    auto* menu = new wxMenu;
    for (const auto& [choice, label] : g_shell->items) {
        if (choice == MenuChoice::Exit) {
            if (menu->GetMenuItemCount() > 0) {
                menu->AppendSeparator();
            }
            menu->Append(kMenuExit, label);
        } else if (choice == MenuChoice::Settings) {
            menu->Append(kMenuSettings, label);
        } else {
            // Rust gives only the choices above; another is a logic bug,
            // which must not leave Verbatim running.
            std::abort();
        }
    }
    return menu;
}

void OnMenu(wxCommandEvent& event) {
    switch (event.GetId()) {
    case kMenuSettings:
        g_shell->core.menu_chosen(MenuChoice::Settings);
        break;
    case kMenuExit:
        g_shell->core.menu_chosen(MenuChoice::Exit);
        break;
    default:
        event.Skip();
    }
}

void ClickButton(wxButton* button) {
    wxCommandEvent click(wxEVT_BUTTON, button->GetId());
    click.SetEventObject(button);
    button->Command(click);
}

void CloseDialog(DialogKind kind);

// The Speech page: the synthesizer group (a read-only field naming the
// synthesizer and a Change button) above the controls generated from the
// settings host's descriptors, which live in their own panel so a
// synthesizer change can replace them wholesale.
class SpeechPanel : public wxPanel {
public:
    SpeechPanel(wxWindow* parent, wxWindow* dialog)
        : wxPanel(parent), dialog_(dialog) {
        const SpeechPage page = OpenPages().speech_page();
        sizer_ = new wxBoxSizer(wxVERTICAL);

        auto* group = new wxStaticBoxSizer(wxVERTICAL, this, Text(page.synthesizer_group));
        auto* row = new wxBoxSizer(wxHORIZONTAL);
        name_ = new wxTextCtrl(this, wxID_ANY, Text(page.synthesizer_name), wxDefaultPosition,
                               wxDefaultSize, wxTE_READONLY);
        // The field has no label control of its own; the group names it.
        // Without a name it is announced as a bare "edit".
        name_->SetName(Text(page.synthesizer_field_name));
        change_ = new wxButton(this, wxID_ANY, Text(page.change));
        row->Add(name_, 1, wxEXPAND | wxALL, 5);
        row->Add(change_, 0, wxALL, 5);
        group->Add(row, 0, wxEXPAND | wxALL, 5);
        sizer_->Add(group, 0, wxEXPAND | wxALL, 5);

        controls_ = BuildControls(page);
        sizer_->Add(controls_, 1, wxEXPAND | wxALL, 5);
        SetSizer(sizer_);

        change_->Bind(wxEVT_BUTTON, [this](wxCommandEvent&) { ChangeSynthesizer(); });
    }

    wxButton* change() const { return change_; }
    wxTextCtrl* name() const { return name_; }

    // The active synthesizer changed: rebuilds the generated controls for
    // it and names it.
    void Rebuild() {
        const SpeechPage page = OpenPages().speech_page();
        // Hidden first so the old controls give up their share of the
        // sizer at once; destroying a child window detaches it.
        controls_->Hide();
        controls_->Destroy();
        controls_ = BuildControls(page);
        sizer_->Add(controls_, 1, wxEXPAND | wxALL, 5);
        name_->SetValue(Text(page.synthesizer_name));
        Layout();
    }

    // Sets control `index` of the controls built as `generation` to the
    // driver's value, after the driver refused or clamped a change. Setting
    // a value from code reports no change, so nothing is sent back.
    void SetControl(std::uint32_t generation, std::size_t index, std::int32_t value) {
        if (generation != generation_ || index >= controls_by_index_.size()) {
            return;
        }
        wxWindow* control = controls_by_index_[index];
        if (auto* slider = wxDynamicCast(control, wxSlider)) {
            slider->SetValue(value);
        } else if (auto* choice = wxDynamicCast(control, wxChoice)) {
            choice->SetSelection(value);
        } else if (auto* check = wxDynamicCast(control, wxCheckBox)) {
            check->SetValue(value != 0);
        }
    }

private:
    wxPanel* BuildControls(const SpeechPage& page) {
        auto* panel = new wxPanel(this);
        auto* sizer = new wxBoxSizer(wxVERTICAL);
        const std::uint32_t generation = page.generation;
        generation_ = generation;
        controls_by_index_.assign(page.controls.size(), nullptr);
        for (std::size_t index = 0; index < page.controls.size(); ++index) {
            const SettingControl& control = page.controls[index];
            if (control.kind == ControlKind::Slider) {
                auto* label = new wxStaticText(panel, wxID_ANY, Text(control.label));
                auto* slider =
                    new wxSlider(panel, wxID_ANY, control.value, control.min, control.max);
                slider->SetLineSize(control.line_size);
                slider->SetPageSize(control.page_size);
                sizer->Add(label, 0, wxLEFT | wxTOP, 3);
                sizer->Add(slider, 0, wxEXPAND | wxALL, 3);
                controls_by_index_[index] = slider;
                slider->Bind(wxEVT_SLIDER, [generation, index, slider](wxCommandEvent&) {
                    OpenPages().slider_changed(generation, index, slider->GetValue());
                });
            } else if (control.kind == ControlKind::Choice) {
                auto* label = new wxStaticText(panel, wxID_ANY, Text(control.label));
                auto* choice = new wxChoice(panel, wxID_ANY);
                // Frozen while filled: wxWidgets otherwise resizes the
                // dropdown after every entry, which took up to half a second
                // for eSpeak NG's voices. Thawing does not resize it, so it
                // is resized once, to its own size, afterwards.
                choice->Freeze();
                for (const rust::String& option : control.options) {
                    choice->Append(Text(option));
                }
                choice->Thaw();
                choice->SetSize(choice->GetSize());
                if (control.selection >= 0) {
                    choice->SetSelection(control.selection);
                }
                sizer->Add(label, 0, wxLEFT | wxTOP, 3);
                sizer->Add(choice, 0, wxEXPAND | wxALL, 3);
                controls_by_index_[index] = choice;
                choice->Bind(wxEVT_CHOICE, [generation, index, choice](wxCommandEvent&) {
                    const int selection = choice->GetSelection();
                    if (selection != wxNOT_FOUND) {
                        OpenPages().choice_changed(generation, index,
                                                     static_cast<std::size_t>(selection));
                    }
                });
            } else if (control.kind == ControlKind::Toggle) {
                auto* check = new wxCheckBox(panel, wxID_ANY, Text(control.label));
                check->SetValue(control.checked);
                // A check box has no separate label to be named by; without
                // a name it is announced by wxWidgets' default, "check".
                check->SetName(Text(control.name));
                sizer->Add(check, 0, wxALL, 3);
                controls_by_index_[index] = check;
                check->Bind(wxEVT_CHECKBOX, [generation, index](wxCommandEvent& event) {
                    OpenPages().toggle_changed(generation, index, event.IsChecked());
                });
            }
        }
        panel->SetSizer(sizer);
        return panel;
    }

    // Runs the modal Select Synthesizer dialog. OK starts the switch to the
    // chosen synthesizer without waiting for it, and the dialog says the
    // switch is under way; synthesizer_switched rebuilds the generated
    // controls and closes the dialog once it succeeds, or says it failed
    // and leaves the dialog open, as NVDA's does.
    void ChangeSynthesizer() {
        const SynthesizerPicker picker = OpenPages().synthesizer_picker();
        {
            wxDialog dialog(dialog_, wxID_ANY, Text(picker.title), wxDefaultPosition,
                            wxDefaultSize, wxDEFAULT_DIALOG_STYLE);
            auto* outer = new wxBoxSizer(wxVERTICAL);
            auto* label = new wxStaticText(&dialog, wxID_ANY, Text(picker.label));
            auto* choice = new wxChoice(&dialog, wxID_ANY);
            for (const rust::String& name : picker.names) {
                choice->Append(Text(name));
            }
            if (picker.active < picker.names.size()) {
                choice->SetSelection(static_cast<int>(picker.active));
            }
            outer->Add(label, 0, wxALL, 8);
            outer->Add(choice, 0, wxEXPAND | wxALL, 8);
            // Empty, and so not read as the dialog's text, until a switch
            // starts.
            auto* status = new wxStaticText(&dialog, wxID_ANY, wxEmptyString);
            outer->Add(status, 0, wxLEFT | wxRIGHT, 8);

            auto* buttons = new wxStdDialogButtonSizer();
            auto* ok = new wxButton(&dialog, wxID_OK, Text(picker.ok));
            auto* cancel = new wxButton(&dialog, wxID_CANCEL, Text(picker.cancel));
            buttons->AddButton(ok);
            buttons->AddButton(cancel);
            buttons->Realize();
            outer->Add(buttons, 0, wxEXPAND | wxALL, 8);

            dialog.SetSizer(outer);
            dialog.SetAffirmativeId(wxID_OK);
            dialog.SetEscapeId(wxID_CANCEL);
            ok->SetDefault();
            // Handled here and not passed on, so OK does not close the
            // dialog by itself.
            const wxString switching = Text(picker.switching);
            ok->Bind(wxEVT_BUTTON, [&dialog, choice, status, switching](wxCommandEvent&) {
                const int selection = choice->GetSelection();
                if (selection == wxNOT_FOUND) {
                    dialog.EndModal(wxID_OK);
                    return;
                }
                switch (OpenPages().choose_synthesizer(static_cast<std::size_t>(selection))) {
                case SynthesizerChoice::Unchanged:
                    dialog.EndModal(wxID_OK);
                    break;
                case SynthesizerChoice::Switching:
                    status->SetLabel(switching);
                    dialog.Fit();
                    break;
                default:
                    break;
                }
            });
            dialog.Fit();
            dialog.Centre();

            g_shell->modal = &dialog;
            g_shell->picker_status = status;
            dialog.ShowModal();
            // Shutdown can arrive during the modal loop; it ends the loop
            // and destroys the settings dialog, so nothing more is done.
            g_shell->modal = nullptr;
            g_shell->picker_status = nullptr;
        }
    }

    wxWindow* dialog_;
    wxBoxSizer* sizer_ = nullptr;
    wxTextCtrl* name_ = nullptr;
    wxButton* change_ = nullptr;
    wxPanel* controls_ = nullptr;
    // The generation the controls were built for, and each control by its
    // index in the page, for setting one to the driver's value.
    std::uint32_t generation_ = 0;
    std::vector<wxWindow*> controls_by_index_;
};

// Puts `items` in `choice` and selects `selection` (-1 for none), touching
// the widget only where it differs, so a focused choice keeps its place and
// is not announced again.
void SetChoice(wxChoice* choice, const rust::Vec<rust::String>& items, std::int32_t selection) {
    bool same = choice->GetCount() == items.size();
    for (std::size_t index = 0; same && index < items.size(); ++index) {
        same = choice->GetString(static_cast<unsigned int>(index)) == Text(items[index]);
    }
    if (!same) {
        choice->Freeze();
        choice->Clear();
        for (const rust::String& item : items) {
            choice->Append(Text(item));
        }
        choice->Thaw();
    }
    const int wanted = selection >= 0 ? selection : wxNOT_FOUND;
    if (choice->GetSelection() != wanted) {
        choice->SetSelection(wanted);
    }
}

// Sets a text field's value without raising a change event, when it differs.
void SetValue(wxTextCtrl* text, const rust::String& value) {
    const wxString wanted = Text(value);
    if (text->GetValue() != wanted) {
        text->ChangeValue(wanted);
    }
}

// Enables or disables `window`. A control disabled while it has the focus
// hands the focus to `fallback` first, so the focus never rests on a control
// that cannot be used (Reset, once it has reset, for instance).
void EnableKeepingFocus(wxWindow* window, bool enabled, wxWindow* fallback) {
    if (!enabled && wxWindow::FindFocus() == window) {
        fallback->SetFocus();
    }
    window->Enable(enabled);
}

// A tree item's indication, by its index in the catalogue; -1 for a
// category.
class IndicationData : public wxTreeItemData {
public:
    explicit IndicationData(std::int64_t indication) : indication_(indication) {}
    std::int64_t indication() const { return indication_; }

private:
    std::int64_t indication_;
};

// The Theme page: the theme list,
// its description, the settings that go with it, the indications tree with
// a find field, the selected indication's controls, and the theme buttons.
// Rust holds the state (crates/verbatim-gui/src/theme_panel.rs); after every
// change this asks it for the page again and updates what differs.
class ThemePanel : public wxPanel {
public:
    ThemePanel(wxWindow* parent, wxWindow* dialog) : wxPanel(parent), dialog_(dialog) {
        page_ = OpenPages().theme_page();
        auto* sizer = new wxBoxSizer(wxVERTICAL);

        // Each label is made just before its control, so the control is
        // named by it and the tab order follows the page from top to bottom.
        auto* top = new wxBoxSizer(wxHORIZONTAL);
        top->Add(new wxStaticText(this, wxID_ANY, Text(page_.theme_label)), 0,
                 wxALIGN_CENTER_VERTICAL | wxALL, 3);
        theme_ = new wxChoice(this, wxID_ANY);
        top->Add(theme_, 1, wxEXPAND | wxALL, 3);
        sizer->Add(top, 0, wxEXPAND);

        sizer->Add(new wxStaticText(this, wxID_ANY, Text(page_.description_label)), 0,
                   wxLEFT | wxTOP, 3);
        description_ = new wxTextCtrl(this, wxID_ANY, wxString(), wxDefaultPosition,
                                      wxSize(-1, 60), wxTE_MULTILINE | wxTE_READONLY);
        sizer->Add(description_, 0, wxEXPAND | wxALL, 3);

        auto* options = new wxBoxSizer(wxHORIZONTAL);
        options->Add(new wxStaticText(this, wxID_ANY, Text(page_.volume_label)), 0,
                     wxALIGN_CENTER_VERTICAL | wxALL, 3);
        volume_ = new wxSlider(this, wxID_ANY, page_.volume, 0, 100);
        volume_->SetLineSize(5);
        volume_->SetPageSize(10);
        options->Add(volume_, 1, wxEXPAND | wxALL, 3);
        say_all_ = new wxCheckBox(this, wxID_ANY, Text(page_.say_all_label));
        // A check box has no separate label to be named by.
        say_all_->SetName(Text(page_.say_all_name));
        options->Add(say_all_, 0, wxALIGN_CENTER_VERTICAL | wxALL, 3);
        speak_sounded_ = new wxCheckBox(this, wxID_ANY, Text(page_.speak_sounded_label));
        speak_sounded_->SetName(Text(page_.speak_sounded_name));
        options->Add(speak_sounded_, 0, wxALIGN_CENTER_VERTICAL | wxALL, 3);
        sizer->Add(options, 0, wxEXPAND);

        auto* body = new wxBoxSizer(wxHORIZONTAL);
        auto* left = new wxBoxSizer(wxVERTICAL);
        left->Add(new wxStaticText(this, wxID_ANY, Text(page_.find_label)), 0, wxLEFT | wxTOP, 3);
        find_ = new wxTextCtrl(this, wxID_ANY);
        left->Add(find_, 0, wxEXPAND | wxALL, 3);
        left->Add(new wxStaticText(this, wxID_ANY, Text(page_.indications_label)), 0,
                  wxLEFT | wxTOP, 3);
        tree_ = new wxTreeCtrl(this, wxID_ANY, wxDefaultPosition, wxSize(-1, 160),
                               wxTR_HIDE_ROOT | wxTR_HAS_BUTTONS | wxTR_LINES_AT_ROOT |
                                   wxTR_SINGLE);
        left->Add(tree_, 1, wxEXPAND | wxALL, 3);
        body->Add(left, 1, wxEXPAND);

        auto* right = new wxBoxSizer(wxVERTICAL);
        right->Add(new wxStaticText(this, wxID_ANY, Text(page_.report_label)), 0,
                   wxLEFT | wxTOP, 3);
        report_ = new wxChoice(this, wxID_ANY);
        right->Add(report_, 0, wxEXPAND | wxALL, 3);
        right->Add(new wxStaticText(this, wxID_ANY, Text(page_.sound_label)), 0, wxLEFT | wxTOP,
                   3);
        sound_ = new wxChoice(this, wxID_ANY);
        right->Add(sound_, 0, wxEXPAND | wxALL, 3);
        right->Add(new wxStaticText(this, wxID_ANY, Text(page_.words_label)), 0, wxLEFT | wxTOP,
                   3);
        words_ = new wxTextCtrl(this, wxID_ANY);
        right->Add(words_, 0, wxEXPAND | wxALL, 3);
        right->Add(new wxStaticText(this, wxID_ANY, Text(page_.voice_label)), 0, wxLEFT | wxTOP,
                   3);
        voice_ = new wxChoice(this, wxID_ANY);
        right->Add(voice_, 0, wxEXPAND | wxALL, 3);
        auto* indication_buttons = new wxBoxSizer(wxHORIZONTAL);
        preview_ = new wxButton(this, wxID_ANY, Text(page_.preview));
        reset_ = new wxButton(this, wxID_ANY, Text(page_.reset));
        indication_buttons->Add(preview_, 0, wxALL, 3);
        indication_buttons->Add(reset_, 0, wxALL, 3);
        right->Add(indication_buttons, 0);
        body->Add(right, 1, wxEXPAND);
        sizer->Add(body, 1, wxEXPAND);

        auto* theme_buttons = new wxBoxSizer(wxHORIZONTAL);
        new_ = new wxButton(this, wxID_ANY, Text(page_.new_theme));
        rename_ = new wxButton(this, wxID_ANY, Text(page_.rename));
        import_ = new wxButton(this, wxID_ANY, Text(page_.import_label));
        export_ = new wxButton(this, wxID_ANY, Text(page_.export_label));
        remove_ = new wxButton(this, wxID_ANY, Text(page_.remove));
        for (wxButton* button : {new_, rename_, import_, export_, remove_}) {
            theme_buttons->Add(button, 0, wxALL, 3);
        }
        sizer->Add(theme_buttons, 0);
        SetSizer(sizer);

        Wire();
        RebuildTree();
        RefreshAll();
    }

    wxChoice* sound() const { return sound_; }

    // Space on the sound choice: plays the sound it shows.
    void PlaySound() { OpenPages().play_indication_sound(); }

    // The page as Rust has it after OK or Apply, whose choice can change
    // the list (the configured theme not installed leaves it once another
    // is applied) and which themes can be removed.
    void Committed() { RefreshAll(); }

private:
    // Connects every control to what Rust does with it.
    void Wire() {
        theme_->Bind(wxEVT_CHOICE, [this](wxCommandEvent&) {
            const int selection = theme_->GetSelection();
            if (selection != wxNOT_FOUND) {
                OpenPages().theme_chosen(static_cast<std::size_t>(selection));
                RefreshAll();
            }
        });
        volume_->Bind(wxEVT_SLIDER,
                      [this](wxCommandEvent&) { OpenPages().volume_changed(volume_->GetValue()); });
        say_all_->Bind(wxEVT_CHECKBOX, [](wxCommandEvent& event) {
            OpenPages().say_all_changed(event.IsChecked());
        });
        speak_sounded_->Bind(wxEVT_CHECKBOX, [](wxCommandEvent& event) {
            OpenPages().speak_sounded_changed(event.IsChecked());
        });
        find_->Bind(wxEVT_TEXT, [this](wxCommandEvent&) {
            const std::string text = Utf8(find_->GetValue());
            OpenPages().theme_filter_changed(Str(text));
            RebuildTree();
        });
        tree_->Bind(wxEVT_TREE_SEL_CHANGED, [this](wxTreeEvent& event) {
            if (!rebuilding_) {
                SelectIndication(event.GetItem());
            }
        });
        report_->Bind(wxEVT_CHOICE, [this](wxCommandEvent&) {
            const int selection = report_->GetSelection();
            if (selection != wxNOT_FOUND) {
                Edit(OpenPages().report_changed(static_cast<std::size_t>(selection)));
            }
        });
        sound_->Bind(wxEVT_CHOICE, [this](wxCommandEvent&) {
            const int selection = sound_->GetSelection();
            if (selection == wxNOT_FOUND) {
                return;
            }
            if (selection == sound_browse_) {
                BrowseSound();
            } else {
                Edit(OpenPages().sound_changed(static_cast<std::size_t>(selection)));
            }
        });
        words_->Bind(wxEVT_TEXT, [this](wxCommandEvent&) {
            const std::string text = Utf8(words_->GetValue());
            Edit(OpenPages().words_changed(Str(text)));
        });
        voice_->Bind(wxEVT_CHOICE, [this](wxCommandEvent&) {
            const int selection = voice_->GetSelection();
            if (selection != wxNOT_FOUND) {
                Edit(OpenPages().voice_changed(static_cast<std::size_t>(selection)));
            }
        });
        preview_->Bind(wxEVT_BUTTON, [](wxCommandEvent&) { OpenPages().preview_indication(); });
        reset_->Bind(wxEVT_BUTTON,
                     [this](wxCommandEvent&) { Edit(OpenPages().reset_indication()); });
        new_->Bind(wxEVT_BUTTON, [this](wxCommandEvent&) {
            std::string name;
            if (AskName(page_.prompts.new_prompt, page_.prompts.new_title, page_.prompts.new_name,
                        name)) {
                Report(OpenPages().new_theme(Str(name)));
            }
        });
        rename_->Bind(wxEVT_BUTTON, [this](wxCommandEvent&) {
            std::string name;
            if (AskName(page_.prompts.rename_prompt, page_.prompts.rename_title,
                        page_.prompts.name, name)) {
                Report(OpenPages().rename_theme(Str(name)));
            }
        });
        import_->Bind(wxEVT_BUTTON, [this](wxCommandEvent&) {
            std::string path;
            if (AskFile(page_.prompts.import_title, rust::String(), page_.prompts.package_filter,
                        wxFD_OPEN | wxFD_FILE_MUST_EXIST, path)) {
                Report(OpenPages().import_theme(Str(path)));
            }
        });
        export_->Bind(wxEVT_BUTTON, [this](wxCommandEvent&) {
            std::string path;
            if (AskFile(page_.prompts.export_title, page_.prompts.export_file,
                        page_.prompts.package_filter, wxFD_SAVE | wxFD_OVERWRITE_PROMPT, path)) {
                Report(OpenPages().export_theme(Str(path)));
            }
        });
        remove_->Bind(wxEVT_BUTTON, [this](wxCommandEvent&) {
            const bool yes =
                AskYesNo(dialog_, Text(page_.prompts.remove_title),
                         Text(page_.prompts.remove_question), wxNO_DEFAULT | wxICON_QUESTION);
            if (yes && !g_shell->shutting_down) {
                Report(OpenPages().remove_theme());
            }
        });
    }

    // Asks for a name in a modal prompt starting with `initial`. False when
    // it was cancelled, or Verbatim is shutting down.
    bool AskName(const rust::String& prompt, const rust::String& title,
                 const rust::String& initial, std::string& name) {
        wxTextEntryDialog ask(dialog_, Text(prompt), Text(title), Text(initial));
        g_shell->modal = &ask;
        const int answer = ask.ShowModal();
        g_shell->modal = nullptr;
        if (g_shell->shutting_down || answer != wxID_OK) {
            return false;
        }
        name = Utf8(ask.GetValue());
        return true;
    }

    // Asks for a file in the system's file dialog. False when it was
    // cancelled, or Verbatim is shutting down.
    bool AskFile(const rust::String& title, const rust::String& file, const rust::String& filter,
                 long style, std::string& path) {
        wxFileDialog ask(dialog_, Text(title), wxString(), Text(file), Text(filter), style);
        int answer = wxID_CANCEL;
        {
            const NativeModal box(Text(title));
            answer = ask.ShowModal();
        }
        if (g_shell->shutting_down || answer != wxID_OK) {
            return false;
        }
        path = Utf8(ask.GetPath());
        return true;
    }

    // Shows why an operation failed, if it did, then the page as it now is.
    void Report(const rust::String& error) {
        if (!error.empty()) {
            wxMessageDialog message(dialog_, Text(error), Text(page_.prompts.error_title),
                                    wxOK | wxICON_ERROR);
            {
                const NativeModal box(message.GetCaption());
                message.ShowModal();
            }
            if (g_shell->shutting_down) {
                return;
            }
        }
        RefreshAll();
    }

    // Carries out what became of a change to an indication: asks for a new
    // theme's name when the change is to the built-in theme, then reports.
    void Edit(ThemeEdit edit) {
        if (edit.needs_name) {
            std::string name;
            const bool accepted = AskName(edit.prompt, edit.prompt_title, edit.suggested_name, name);
            if (g_shell->shutting_down) {
                return;
            }
            edit = OpenPages().theme_named(Str(name), accepted);
        }
        Report(edit.error);
    }

    void BrowseSound() {
        std::string path;
        if (AskFile(page_.prompts.sound_title, rust::String(), page_.prompts.sound_filter,
                    wxFD_OPEN | wxFD_FILE_MUST_EXIST, path)) {
            Edit(OpenPages().sound_browsed(Str(path)));
        } else if (!g_shell->shutting_down) {
            RefreshControls();
        }
    }

    void SelectIndication(const wxTreeItemId& item) {
        std::int64_t indication = -1;
        if (item.IsOk()) {
            if (const auto* data = dynamic_cast<IndicationData*>(tree_->GetItemData(item))) {
                indication = data->indication();
            }
        }
        OpenPages().indication_selected(indication);
        RefreshControls();
    }

    // Builds the tree afresh, as the find field filters it, keeping the
    // selected indication selected when it is still listed.
    void RebuildTree() {
        std::int64_t selected = -1;
        const wxTreeItemId current = tree_->GetSelection();
        if (current.IsOk()) {
            if (const auto* data = dynamic_cast<IndicationData*>(tree_->GetItemData(current))) {
                selected = data->indication();
            }
        }
        const rust::Vec<ThemeTreeCategory> categories = OpenPages().theme_tree();
        const bool filtered = !find_->GetValue().empty();
        rebuilding_ = true;
        tree_->Freeze();
        // Clear the selection first, through wx. Deleting the selected item
        // makes the native tree select another one, and wxMSW takes that
        // selection change for a mouse click and gives the tree the focus,
        // taking it from the find field the user is typing in.
        tree_->Unselect();
        tree_->DeleteAllItems();
        items_.clear();
        const wxTreeItemId root = tree_->AddRoot(wxString());
        wxTreeItemId reselect;
        for (const ThemeTreeCategory& category : categories) {
            const wxTreeItemId parent =
                tree_->AppendItem(root, Text(category.label), -1, -1, new IndicationData(-1));
            // With nothing else to select, the first category is, so the
            // tree always has a selection to announce when it gets focus.
            if (!reselect.IsOk()) {
                reselect = parent;
            }
            for (const ThemeTreeItem& item : category.items) {
                const auto indication = static_cast<std::int64_t>(item.indication);
                const wxTreeItemId id = tree_->AppendItem(parent, Text(item.label), -1, -1,
                                                          new IndicationData(indication));
                items_[indication] = id;
                if (indication == selected && selected >= 0) {
                    reselect = id;
                }
            }
            if (filtered) {
                tree_->Expand(parent);
            }
        }
        if (reselect.IsOk()) {
            tree_->SelectItem(reselect);
            tree_->EnsureVisible(reselect);
        }
        tree_->Thaw();
        rebuilding_ = false;
        SelectIndication(tree_->GetSelection());
    }

    // Updates the tree's labels after a change, rebuilding it only when the
    // find field now lists other indications.
    void RefreshTree() {
        const rust::Vec<ThemeTreeCategory> categories = OpenPages().theme_tree();
        std::size_t count = 0;
        bool same = true;
        for (const ThemeTreeCategory& category : categories) {
            for (const ThemeTreeItem& item : category.items) {
                ++count;
                same = same && items_.count(static_cast<std::int64_t>(item.indication)) == 1;
            }
        }
        if (!same || count != items_.size()) {
            RebuildTree();
            return;
        }
        for (const ThemeTreeCategory& category : categories) {
            for (const ThemeTreeItem& item : category.items) {
                const wxTreeItemId id = items_[static_cast<std::int64_t>(item.indication)];
                const wxString label = Text(item.label);
                if (tree_->GetItemText(id) != label) {
                    tree_->SetItemText(id, label);
                }
            }
        }
    }

    // The page, the tree's labels, and the indication's controls as Rust
    // now has them.
    void RefreshAll() {
        page_ = OpenPages().theme_page();
        SetChoice(theme_, page_.themes, page_.selected);
        SetValue(description_, page_.description);
        if (volume_->GetValue() != page_.volume) {
            volume_->SetValue(page_.volume);
        }
        if (say_all_->GetValue() != page_.say_all) {
            say_all_->SetValue(page_.say_all);
        }
        if (speak_sounded_->GetValue() != page_.speak_sounded) {
            speak_sounded_->SetValue(page_.speak_sounded);
        }
        EnableKeepingFocus(rename_, page_.can_rename, theme_);
        EnableKeepingFocus(export_, page_.can_rename, theme_);
        EnableKeepingFocus(remove_, page_.can_remove, theme_);
        RefreshTree();
        RefreshControls();
    }

    void RefreshControls() {
        const IndicationControls controls = OpenPages().indication_controls();
        SetChoice(report_, controls.report_options, controls.report);
        EnableKeepingFocus(report_, controls.report_enabled, tree_);
        SetChoice(sound_, controls.sound_options, controls.sound);
        EnableKeepingFocus(sound_, controls.sound_enabled, tree_);
        sound_browse_ = controls.sound_browse;
        SetValue(words_, controls.words);
        EnableKeepingFocus(words_, controls.words_enabled, tree_);
        SetChoice(voice_, controls.voice_options, controls.voice);
        EnableKeepingFocus(voice_, controls.voice_enabled, tree_);
        EnableKeepingFocus(preview_, controls.preview_enabled, tree_);
        EnableKeepingFocus(reset_, controls.reset_enabled, tree_);
    }

    wxWindow* dialog_;
    ThemePage page_;
    wxChoice* theme_ = nullptr;
    wxTextCtrl* description_ = nullptr;
    wxSlider* volume_ = nullptr;
    wxCheckBox* say_all_ = nullptr;
    wxCheckBox* speak_sounded_ = nullptr;
    wxTextCtrl* find_ = nullptr;
    wxTreeCtrl* tree_ = nullptr;
    wxChoice* report_ = nullptr;
    wxChoice* sound_ = nullptr;
    wxTextCtrl* words_ = nullptr;
    wxChoice* voice_ = nullptr;
    wxButton* preview_ = nullptr;
    wxButton* reset_ = nullptr;
    wxButton* new_ = nullptr;
    wxButton* rename_ = nullptr;
    wxButton* import_ = nullptr;
    wxButton* export_ = nullptr;
    wxButton* remove_ = nullptr;
    std::int32_t sound_browse_ = -1;
    // The tree item of each listed indication, by its catalogue index.
    std::map<std::int64_t, wxTreeItemId> items_;
    // Set while the tree is rebuilt, whose selection events are its own.
    bool rebuilding_ = false;
};

// Gives a window its MSAA description, which both readers say with it: a
// page's or a group's as the focus enters it, a control's each time it is
// focused. A page is a property page too, as NVDA's panels are
// (settingsDialogs.py, SettingsPanelAccessible). Everything else falls back
// to the standard window's own answers.
class Described : public wxAccessible {
public:
    enum class What { Page, Control };

    Described(wxWindow* window, const wxString& description, What what)
        : wxAccessible(window), description_(description), what_(what) {}

    wxAccStatus GetRole(int childId, wxAccRole* role) override {
        if (childId != wxACC_SELF || what_ != What::Page) {
            return wxACC_NOT_IMPLEMENTED;
        }
        *role = wxROLE_SYSTEM_PROPERTYPAGE;
        return wxACC_OK;
    }

    wxAccStatus GetDescription(int childId, wxString* description) override {
        if (childId != wxACC_SELF || description_.empty()) {
            return wxACC_NOT_IMPLEMENTED;
        }
        *description = description_;
        return wxACC_OK;
    }

private:
    wxString description_;
    What what_;
};

// Gives a slider its position as its MSAA value. A standard trackbar's
// value is its position as a percentage of its range, which is the
// position itself only for a range of 0 to 100; a line limit's range is 1
// to 10,000, so 30 read as 0.
class SliderPositionAccessible : public Described {
public:
    explicit SliderPositionAccessible(wxSlider* slider, const wxString& description = wxString())
        : Described(slider, description, What::Control), slider_(slider) {}

    wxAccStatus GetValue(int childId, wxString* value) override {
        if (childId != wxACC_SELF) {
            return wxACC_NOT_IMPLEMENTED;
        }
        *value = wxString::Format("%d", slider_->GetValue());
        return wxACC_OK;
    }

private:
    wxSlider* slider_;
};

// The Terminal page (docs/parity/system.md, "The
// terminal settings"): "Report new output", the two line limits as sliders, and
// speaking passwords typed in terminals, top to bottom, which is also the
// tab order. Rust holds the state (crates/verbatim-gui/src/terminal_panel.rs),
// which keeps each change until Apply or OK.
class TerminalPanel : public wxPanel {
public:
    explicit TerminalPanel(wxWindow* parent) : wxPanel(parent) {
        const TerminalPage page = OpenPages().terminal_page();
        auto* sizer = new wxBoxSizer(wxVERTICAL);

        report_output_ = new wxCheckBox(this, wxID_ANY, Text(page.report_output_label));
        report_output_->SetValue(page.report_output);
        // A check box has no separate label to be named by.
        report_output_->SetName(Text(page.report_output_name));
        sizer->Add(report_output_, 0, wxALL, 3);

        // Each label is made just before its slider, so the slider is named
        // by it. The sliders' range is the limits' range, and each reads its
        // position as its value (SliderPositionAccessible).
        sizer->Add(new wxStaticText(this, wxID_ANY, Text(page.full_lines_label)), 0,
                   wxLEFT | wxTOP, 3);
        full_lines_ =
            new wxSlider(this, wxID_ANY, page.full_lines, page.min_lines, page.max_lines);
        full_lines_->SetLineSize(1);
        full_lines_->SetPageSize(10);
        full_lines_->SetAccessible(new SliderPositionAccessible(full_lines_));
        sizer->Add(full_lines_, 0, wxEXPAND | wxALL, 3);

        sizer->Add(new wxStaticText(this, wxID_ANY, Text(page.last_lines_label)), 0,
                   wxLEFT | wxTOP, 3);
        last_lines_ =
            new wxSlider(this, wxID_ANY, page.last_lines, page.min_lines, page.max_lines);
        last_lines_->SetLineSize(1);
        last_lines_->SetPageSize(10);
        last_lines_->SetAccessible(new SliderPositionAccessible(last_lines_));
        sizer->Add(last_lines_, 0, wxEXPAND | wxALL, 3);

        speak_passwords_ = new wxCheckBox(this, wxID_ANY, Text(page.speak_passwords_label));
        speak_passwords_->SetValue(page.speak_passwords);
        speak_passwords_->SetName(Text(page.speak_passwords_name));
        sizer->Add(speak_passwords_, 0, wxALL, 3);
        SetSizer(sizer);

        report_output_->Bind(wxEVT_CHECKBOX, [](wxCommandEvent& event) {
            OpenPages().terminal_report_output_changed(event.IsChecked());
        });
        full_lines_->Bind(wxEVT_SLIDER, [this](wxCommandEvent&) {
            OpenPages().terminal_full_lines_changed(full_lines_->GetValue());
        });
        last_lines_->Bind(wxEVT_SLIDER, [this](wxCommandEvent&) {
            OpenPages().terminal_last_lines_changed(last_lines_->GetValue());
        });
        speak_passwords_->Bind(wxEVT_CHECKBOX, [](wxCommandEvent& event) {
            OpenPages().terminal_speak_passwords_changed(event.IsChecked());
        });
    }

private:
    wxCheckBox* report_output_ = nullptr;
    wxSlider* full_lines_ = nullptr;
    wxSlider* last_lines_ = nullptr;
    wxCheckBox* speak_passwords_ = nullptr;
};

// A dialog of categories, after NVDA's MultiCategorySettingsDialog: a
// category list on the left swaps the category's page on the right, which is
// built the first time it is shown; OK, Cancel, and Apply sit along the
// bottom. What the pages hold and what the buttons do is a derived class's.
// TODO(port): one class with PagesDialogWindow, once the old app's pages are
// built from their descriptions (docs/roadmap/own-windows.md).
class CategoriesDialog : public wxDialog {
protected:
    struct Category {
        wxString name;
        wxString title;
        wxPanel* panel = nullptr;
    };

    CategoriesDialog(wxWindow* parent, const DialogFrame& words, std::vector<Category> categories)
        : wxDialog(parent, wxID_ANY, wxString(), wxDefaultPosition, wxSize(880, 620),
                   wxDEFAULT_DIALOG_STYLE | wxRESIZE_BORDER),
          categories_(std::move(categories)) {
        SetMinSize(wxSize(520, 360));

        auto* outer = new wxBoxSizer(wxVERTICAL);
        auto* content = new wxBoxSizer(wxHORIZONTAL);

        // The label comes before the list, so the list is named by it.
        auto* left = new wxBoxSizer(wxVERTICAL);
        auto* label = new wxStaticText(this, wxID_ANY, Text(words.categories_label));
        list_ = new wxListCtrl(this, wxID_ANY, wxDefaultPosition, wxDefaultSize,
                               wxLC_REPORT | wxLC_SINGLE_SEL | wxLC_NO_HEADER);
        list_->InsertColumn(0, wxString(), wxLIST_FORMAT_LEFT, 200);
        for (std::size_t index = 0; index < categories_.size(); ++index) {
            list_->InsertItem(static_cast<long>(index), categories_[index].name);
        }
        left->Add(label, 0, wxALL, 5);
        left->Add(list_, 1, wxEXPAND | wxALL, 5);
        content->Add(left, 0, wxEXPAND | wxALL, 0);

        container_ = new wxPanel(this);
        container_sizer_ = new wxBoxSizer(wxVERTICAL);
        container_->SetSizer(container_sizer_);
        content->Add(container_, 1, wxEXPAND | wxALL, 5);
        outer->Add(content, 1, wxEXPAND | wxALL, 0);

        auto* buttons = new wxStdDialogButtonSizer();
        ok_ = new wxButton(this, wxID_OK, Text(words.ok));
        cancel_ = new wxButton(this, wxID_CANCEL, Text(words.cancel));
        apply_ = new wxButton(this, wxID_APPLY, Text(words.apply));
        buttons->AddButton(ok_);
        buttons->AddButton(cancel_);
        buttons->AddButton(apply_);
        buttons->Realize();
        outer->Add(buttons, 0, wxEXPAND | wxALL, 5);

        // Bound here, these run before wxDialog's own button handling,
        // which would only hide a modeless dialog. Escape and the close
        // box arrive as a click on Cancel.
        Bind(wxEVT_BUTTON, [this](wxCommandEvent&) { OnButton(DialogButton::Ok); }, wxID_OK);
        Bind(wxEVT_BUTTON, [this](wxCommandEvent&) { OnButton(DialogButton::Cancel); },
             wxID_CANCEL);
        Bind(wxEVT_BUTTON, [this](wxCommandEvent&) { OnButton(DialogButton::Apply); },
             wxID_APPLY);
        ok_->SetDefault();
        SetAffirmativeId(wxID_OK);
        SetEscapeId(wxID_CANCEL);

        SetSizer(outer);
        Centre();

        list_->Bind(wxEVT_LIST_ITEM_SELECTED, [this](wxListEvent& event) {
            if (event.GetIndex() >= 0) {
                ActivateCategory(static_cast<std::size_t>(event.GetIndex()), false);
            }
        });
        // One hook for the whole dialog: it sees keys from every child,
        // including the controls inside the category pages.
        Bind(wxEVT_CHAR_HOOK, &CategoriesDialog::OnCharHook, this);
    }

    // Shows the category at `first`, with the focus in its page or on the
    // list once the dialog is shown: the last a derived class's constructor
    // does, since it builds a page.
    //
    // Focusing it here would activate the dialog, whose own handling of that
    // focuses the control it had last, the first one of a new dialog, before
    // this focus is done: a reader is told of the list twice, or of the list
    // and then the page. So the control is named as the one it had last.
    void Start(std::size_t first, bool focus_page) {
        ActivateCategory(first, true);
        const bool in_page = focus_page && first < categories_.size();
        // wxDialog's own only tells its Tab navigation; the window it derives
        // from is what an activation restores the focus by.
        wxTopLevelWindow::WXSetPendingFocus(
            in_page ? static_cast<wxWindow*>(categories_[first].panel) : list_);
    }

    // The page of the category at `index`, a child of `parent`.
    virtual wxPanel* BuildPage(std::size_t index, wxWindow* parent) = 0;

    // One of the dialog's three buttons was activated.
    virtual void OnButton(DialogButton button) = 0;

    // What has the focus, of what only a derived class knows.
    virtual SettingsFocus FocusInPages(const wxWindow*) const { return SettingsFocus::Other; }

    // Does what only a derived class's pages can; false leaves the key to
    // the focused control.
    virtual bool ActInPages(SettingsKeyAction) { return false; }

    wxListCtrl* list() const { return list_; }

private:
    // Shows the category at `index`, building its page the first time,
    // and keeps the list selection and the title in step. `update_list` is
    // false when the list itself drove the change.
    void ActivateCategory(std::size_t index, bool update_list) {
        if (index >= categories_.size()) {
            return;
        }
        Category& category = categories_[index];
        if (category.panel == nullptr) {
            category.panel = BuildPage(index, container_);
            container_sizer_->Add(category.panel, 1, wxEXPAND | wxALL, 0);
        }
        for (std::size_t other = 0; other < categories_.size(); ++other) {
            if (categories_[other].panel != nullptr) {
                categories_[other].panel->Show(other == index);
            }
        }
        selected_ = index;
        if (update_list) {
            list_->SetItemState(static_cast<long>(index),
                                wxLIST_STATE_SELECTED | wxLIST_STATE_FOCUSED,
                                wxLIST_STATE_SELECTED | wxLIST_STATE_FOCUSED);
        }
        SetTitle(category.title);
        container_->Layout();
        Layout();
    }

    SettingsFocus FocusOf(const wxWindow* focus) const {
        if (focus == ok_) {
            return SettingsFocus::Ok;
        }
        if (focus == cancel_) {
            return SettingsFocus::Cancel;
        }
        if (focus == apply_) {
            return SettingsFocus::Apply;
        }
        const SettingsFocus inside = FocusInPages(focus);
        if (inside == SettingsFocus::Other && dynamic_cast<const wxButton*>(focus) != nullptr) {
            return SettingsFocus::OtherButton;
        }
        return inside;
    }

    // Shows the next or the previous category. The focus goes to the list
    // first, and then into the new page unless the list had it, as NVDA's
    // does (settingsDialogs.py, MultiCategorySettingsDialog.onCharHook).
    void CycleCategory(bool forward) {
        const bool list_had_focus = list_->HasFocus();
        if (!list_had_focus) {
            list_->SetFocus();
        }
        ActivateCategory(next_category(selected_, categories_.size(), forward), true);
        if (!list_had_focus) {
            categories_[selected_].panel->SetFocus();
        }
    }

    // Asks Rust what the key does (crates/verbatim-gui/src/keys.rs) and
    // does it; a key Rust passes through goes on to the focused control and
    // wxDialog's own handling, which turns Escape into Cancel.
    void OnCharHook(wxKeyEvent& event) {
        wxWindow* focus = wxWindow::FindFocus();
        if (focus == nullptr || wxGetTopLevelParent(focus) != this) {
            event.Skip();
            return;
        }
        SettingsKey key = SettingsKey::Other;
        switch (event.GetKeyCode()) {
        case WXK_RETURN:
        case WXK_NUMPAD_ENTER:
            key = SettingsKey::Enter;
            break;
        case WXK_TAB:
            key = SettingsKey::Tab;
            break;
        case 'S':
            key = SettingsKey::S;
            break;
        case WXK_SPACE:
            key = SettingsKey::Space;
            break;
        default:
            break;
        }
        const SettingsKeyAction action =
            route_settings_key(key, event.ControlDown(), event.ShiftDown(), FocusOf(focus));
        if (action == SettingsKeyAction::NextCategory ||
            action == SettingsKeyAction::PreviousCategory) {
            CycleCategory(action == SettingsKeyAction::NextCategory);
        } else if (action == SettingsKeyAction::Ok) {
            ClickButton(ok_);
        } else if (action == SettingsKeyAction::Cancel) {
            ClickButton(cancel_);
        } else if (action == SettingsKeyAction::Apply) {
            ClickButton(apply_);
        } else if (action == SettingsKeyAction::ActivateFocused) {
            if (auto* button = dynamic_cast<wxButton*>(focus)) {
                ClickButton(button);
            }
        } else if (!ActInPages(action)) {
            event.Skip();
        }
    }

    std::vector<Category> categories_;
    std::size_t selected_ = 0;
    wxListCtrl* list_ = nullptr;
    wxPanel* container_ = nullptr;
    wxBoxSizer* container_sizer_ = nullptr;
    wxButton* ok_ = nullptr;
    wxButton* cancel_ = nullptr;
    wxButton* apply_ = nullptr;
};

// A paragraph shown in a page and heard as the description of what it is
// about. It is a multi-line field, since both readers take a dialog's static
// text and single-line fields as the dialog's own text and would say it
// twice, and Tab passes it by.
class ShownText : public wxTextCtrl {
public:
    ShownText(wxWindow* parent, const wxString& text)
        : wxTextCtrl(parent, wxID_ANY, text, wxDefaultPosition, wxDefaultSize,
                     wxTE_MULTILINE | wxTE_READONLY | wxTE_NO_VSCROLL | wxBORDER_NONE) {
        SetBackgroundColour(parent->GetBackgroundColour());
        // Room for the text at the page's least width.
        const int width = FromDIP(280);
        const int lines = 1 + GetTextExtent(text).GetWidth() / width;
        SetMinSize(wxSize(width, (lines + 1) * GetCharHeight()));
    }

    // wxWidgets asks this as Tab moves the focus; DisableFocusFromKeyboard
    // alone does not keep Tab out of a native text field.
    bool AcceptsFocusFromKeyboard() const override { return false; }
};

// A slider whose Up, Page Up and Home raise it, as NVDA's
// (nvda/source/gui/nvdaControls.py, EnhancedInputSlider): a horizontal
// trackbar's own lower it.
class RisingSlider : public wxSlider {
public:
    RisingSlider(wxWindow* parent, int least, int most)
        : wxSlider(parent, wxID_ANY, least, least, most) {
        Bind(wxEVT_CHAR, &RisingSlider::OnKey, this);
    }

private:
    void OnKey(wxKeyEvent& event) {
        int value = GetValue();
        switch (event.GetKeyCode()) {
        case WXK_UP:
            value += GetLineSize();
            break;
        case WXK_DOWN:
            value -= GetLineSize();
            break;
        case WXK_PAGEUP:
            value += GetPageSize();
            break;
        case WXK_PAGEDOWN:
            value -= GetPageSize();
            break;
        case WXK_HOME:
            value = GetMax();
            break;
        case WXK_END:
            value = GetMin();
            break;
        default:
            event.Skip();
            return;
        }
        SetValue(wxMin(wxMax(value, GetMin()), GetMax()));
        wxCommandEvent moved(wxEVT_SLIDER, GetId());
        moved.SetEventObject(this);
        moved.SetInt(GetValue());
        ProcessWindowEvent(moved);
        // Windows does not always tell of a value that was set, as NVDA found.
        ::NotifyWinEvent(EVENT_OBJECT_VALUECHANGE, GetHWND(), OBJID_CLIENT, CHILDID_SELF);
    }
};

// A read-only field of one line that Tab reaches, for a name the user can read
// but not type. It is multi-line to Windows, as NVDA's is (settingsDialogs.py,
// SpeechSettingsPanel.makeSettings, ExpandoTextCtrl), so that no reader takes it
// for the dialog's own text (ShownText).
class NameField : public wxTextCtrl {
public:
    explicit NameField(wxWindow* parent)
        : wxTextCtrl(parent, wxID_ANY, wxString(), wxDefaultPosition,
                     wxSize(parent->FromDIP(250), -1),
                     wxTE_MULTILINE | wxTE_READONLY | wxTE_NO_VSCROLL) {
        const int height = GetSizeFromTextSize(-1, GetCharHeight()).GetHeight();
        SetMinSize(wxSize(FromDIP(250), height));
    }
};

// The settings dialog of Core's settings. Its pages are data Rust gives
// (crates/verbatim-settings/src/pages.rs), and Rust holds each control's
// state: a widget tells of a change, and then shows what Rust says.
class PagesDialogWindow : public CategoriesDialog {
public:
    PagesDialogWindow(wxWindow* parent, const PagesDialog& model)
        : CategoriesDialog(parent, model.frame, Categories(model)), pages_(model.pages) {
        std::size_t first = 0;
        for (const DialogPage& page : pages_) {
            first_controls_.push_back(first);
            for (const DialogPart& part : page.parts) {
                first += part.controls.size();
            }
        }
        widgets_.resize(first);
        Start(model.first, model.focus_page);
    }

    // Moves the focus to the list of categories.
    void FocusCategories() { list()->SetFocus(); }

    // Has each widget that is built show what Rust says, touching only what
    // differs, so that a focused one is not announced again.
    void Refresh() {
        ShowViews(widgets_, g_shell->core.dialog_views());
        if (own_ != nullptr) {
            ShowViews(own_widgets_, g_shell->core.own_views());
        }
    }

    // Another synthesizer runs: makes the controls of its own settings in place of
    // the old one's, with the focus on the first where it was on one of those. No
    // other control is touched.
    void RebuildOwn() {
        if (own_ == nullptr) {
            return;
        }
        wxPanel* const old = own_;
        wxWindow* const focus = wxWindow::FindFocus();
        const bool had_focus = focus != nullptr && old->IsDescendant(focus);
        // What an activation of the dialog restores the focus to.
        const bool had_last = m_winLastFocused && old->IsDescendant(m_winLastFocused);
        wxWindow* const page = old->GetParent();
        // From here the old controls' events, which one that closes may still
        // send, are not heard.
        BuildOwn(page);
        page->GetSizer()->Replace(old, own_);
        own_->MoveAfterInTabOrder(old);
        Refresh();
        wxWindow* first = own_widgets_.empty() ? list() : own_widgets_.front();
        if (had_focus) {
            first->SetFocus();
        } else if (had_last) {
            WXSetPendingFocus(first);
        }
        old->Destroy();
        page->Layout();
    }

private:
    using OnEdit = std::function<void(std::int32_t)>;

    // A field that names what is chosen, with what it can name.
    struct Named {
        wxTextCtrl* field;
        wxButton* button;
        std::vector<wxString> names;
    };

    // Has each of `widgets` that is built show its view.
    void ShowViews(const std::vector<wxWindow*>& widgets, const rust::Vec<ControlView>& views) {
        // No views once the dialog's state has ended.
        for (std::size_t index = 0; index < views.size() && index < widgets.size(); ++index) {
            wxWindow* widget = widgets[index];
            const ControlView& view = views[index];
            if (widget == nullptr) {
                continue;
            }
            if (view.has_position) {
                Show(widget, view.position);
            }
            if (widget->IsThisEnabled() != view.available) {
                EnableKeepingFocus(widget, view.available, list());
            }
        }
    }

    static std::vector<Category> Categories(const PagesDialog& model) {
        std::vector<Category> categories;
        for (const DialogPage& page : model.pages) {
            categories.push_back(Category{Text(page.name), Text(page.title)});
        }
        return categories;
    }

    void Show(wxWindow* widget, std::int32_t position) const {
        if (auto* check = dynamic_cast<wxCheckBox*>(widget)) {
            if (check->GetValue() != (position != 0)) {
                check->SetValue(position != 0);
            }
        } else if (auto* choice = dynamic_cast<wxChoice*>(widget)) {
            if (choice->GetSelection() != position) {
                choice->SetSelection(position);
            }
        } else if (auto* slider = dynamic_cast<wxSlider*>(widget)) {
            if (slider->GetValue() != position) {
                slider->SetValue(position);
            }
        } else if (auto* typed = dynamic_cast<wxSpinCtrl*>(widget)) {
            if (typed->GetValue() != position) {
                typed->SetValue(position);
            }
        } else if (const Named* named = NamedOf(widget)) {
            const auto place = static_cast<std::size_t>(position);
            if (place < named->names.size() && named->field->GetValue() != named->names[place]) {
                named->field->ChangeValue(named->names[place]);
            }
        }
    }

    // The naming field that `window` is, or whose button it is.
    const Named* NamedOf(const wxWindow* window) const {
        for (const Named& named : named_) {
            if (window == named.field || window == named.button) {
                return &named;
            }
        }
        return nullptr;
    }

    // A group's controls are children of its box, not of the page, as NVDA's
    // are. One with a paragraph of its own, which no page has yet, is a
    // wxStaticBox with a Described of it, and the shown text is a child of the
    // box too: only so do both readers say the paragraph once as the focus enters
    // the group.
    wxPanel* BuildPage(std::size_t index, wxWindow* parent) override {
        const DialogPage& page = pages_[index];
        auto* panel = new wxPanel(parent);
        wxString label = Text(page.name);
        label.Replace("&", "&&");
        panel->SetLabel(label);
        const wxString about = Text(page.about);
        panel->SetAccessible(new Described(panel, about, Described::What::Page));
        auto* sizer = new wxBoxSizer(wxVERTICAL);
        panel->SetSizer(sizer);
        if (!about.empty()) {
            sizer->Add(new ShownText(panel, about), 0, wxEXPAND | wxALL, 3);
        }
        std::size_t at = first_controls_[index];
        for (const DialogPart& part : page.parts) {
            if (part.kind == PartKind::OfSynthesizer) {
                BuildOwn(panel);
                sizer->Add(own_, 0, wxEXPAND);
                continue;
            }
            wxWindow* holder = panel;
            wxSizer* held = sizer;
            if (part.kind == PartKind::Group) {
                auto* group = new wxStaticBoxSizer(wxVERTICAL, panel, Text(part.title));
                sizer->Add(group, 0, wxEXPAND | wxALL, 5);
                holder = group->GetStaticBox();
                held = group;
            }
            for (const DialogControl& control : part.controls) {
                widgets_[at] = BuildWithText(holder, held, control, at);
                ++at;
            }
        }
        Refresh();
        return panel;
    }

    // Builds the page's `control` at `at` among all, and what explains it.
    wxWindow* BuildWithText(wxWindow* parent, wxSizer* sizer, const DialogControl& control,
                            std::size_t at) {
        if (control.kind == ControlKind::Named) {
            return BuildNamed(parent, sizer, control, at);
        }
        wxWindow* widget = Build(parent, sizer, control,
                                 [this, at](std::int32_t position) { Edited(at, position); });
        if (!control.explains.empty()) {
            sizer->Add(new ShownText(parent, Text(control.explains)), 0, wxEXPAND | wxALL, 3);
        }
        return widget;
    }

    // Makes the controls of the synthesizer's own settings, in a panel that is
    // replaced whole.
    void BuildOwn(wxWindow* parent) {
        auto* panel = new wxPanel(parent);
        auto* sizer = new wxBoxSizer(wxVERTICAL);
        panel->SetSizer(sizer);
        own_ = panel;
        own_widgets_.clear();
        const rust::Vec<DialogControl> controls = g_shell->core.own_controls();
        for (std::size_t place = 0; place < controls.size(); ++place) {
            const OnEdit edited = [this, panel, place](std::int32_t position) {
                if (panel == own_) {
                    g_shell->core.own_edited(place, position);
                    Refresh();
                }
            };
            own_widgets_.push_back(Build(panel, sizer, controls[place], edited));
        }
    }

    // A read-only field that names what is chosen, and beside it the button that
    // opens where it is changed.
    wxWindow* BuildNamed(wxWindow* parent, wxSizer* sizer, const DialogControl& control,
                         std::size_t at) {
        auto* row = new wxBoxSizer(wxHORIZONTAL);
        auto* field = new NameField(parent);
        field->SetName(Text(control.name));
        auto* button = new wxButton(parent, wxID_ANY, Text(control.button));
        row->Add(field, 1, wxALL, 5);
        row->Add(button, 0, wxALL, 5);
        sizer->Add(row, 0, wxEXPAND);
        button->Bind(wxEVT_BUTTON,
                     [at](wxCommandEvent&) { g_shell->core.dialog_entered(at); });
        Named named{field, button, {}};
        for (const rust::String& name : control.options) {
            named.names.push_back(Text(name));
        }
        named_.push_back(std::move(named));
        return field;
    }

    wxWindow* Build(wxWindow* parent, wxSizer* sizer, const DialogControl& control,
                    const OnEdit& edited) {
        const wxString explains = Text(control.explains);
        if (control.kind == ControlKind::Toggle) {
            auto* check = new wxCheckBox(parent, wxID_ANY, Text(control.label));
            // A check box has no separate label to be named by; without
            // a name it is announced by wxWidgets' default, "check".
            check->SetName(Text(control.name));
            check->SetAccessible(new Described(check, explains, Described::What::Control));
            sizer->Add(check, 0, wxALL, 3);
            check->Bind(wxEVT_CHECKBOX, [edited](wxCommandEvent& event) {
                edited(event.IsChecked() ? 1 : 0);
            });
            return check;
        }
        sizer->Add(new wxStaticText(parent, wxID_ANY, Text(control.label)), 0, wxLEFT | wxTOP, 3);
        if (control.kind == ControlKind::Choice) {
            auto* choice = new wxChoice(parent, wxID_ANY);
            SetChoice(choice, control.options, -1);
            // Thawing does not resize it to what it was filled with.
            choice->SetSize(choice->GetSize());
            choice->SetAccessible(new Described(choice, explains, Described::What::Control));
            sizer->Add(choice, 0, wxEXPAND | wxALL, 3);
            choice->Bind(wxEVT_CHOICE,
                         [edited](wxCommandEvent& event) { edited(event.GetSelection()); });
            return choice;
        }
        if (control.kind == ControlKind::Slider) {
            auto* slider = new RisingSlider(parent, control.least, control.most);
            slider->SetLineSize(control.step);
            slider->SetPageSize(control.large_step);
            slider->SetAccessible(new SliderPositionAccessible(slider, explains));
            sizer->Add(slider, 0, wxEXPAND | wxALL, 3);
            slider->Bind(wxEVT_SLIDER,
                         [edited, slider](wxCommandEvent&) { edited(slider->GetValue()); });
            return slider;
        }
        if (control.kind == ControlKind::Typed) {
            auto* typed = new wxSpinCtrl(parent, wxID_ANY);
            typed->SetRange(control.least, control.most);
            sizer->Add(typed, 0, wxALL, 3);
            // All of it is selected as the focus comes, so that typing replaces it,
            // as in NVDA's (nvdaControls.py, SelectOnFocusSpinCtrl).
            typed->Bind(wxEVT_SET_FOCUS, [typed](wxFocusEvent& event) {
                typed->SetSelection(-1, -1);
                event.Skip();
            });
            typed->Bind(wxEVT_SPINCTRL,
                        [edited](wxSpinEvent& event) { edited(event.GetPosition()); });
            return typed;
        }
        // Rust names no other kind: a logic bug, which must not leave
        // Verbatim running.
        std::abort();
    }

    // Enter on the field that names the synthesizer presses its button, as
    // NVDA's does (settingsDialogs.py, _enterTriggersOnChangeSynth).
    SettingsFocus FocusInPages(const wxWindow* focus) const override {
        const Named* named = NamedOf(focus);
        if (named == nullptr) {
            return SettingsFocus::Other;
        }
        return focus == named->button ? SettingsFocus::ChangeSynthesizer
                                      : SettingsFocus::SynthesizerName;
    }

    bool ActInPages(SettingsKeyAction action) override {
        const Named* named = NamedOf(wxWindow::FindFocus());
        if (action != SettingsKeyAction::ChangeSynthesizer || named == nullptr) {
            return false;
        }
        ClickButton(named->button);
        return true;
    }

    // One control's value can make another unavailable.
    void Edited(std::size_t at, std::int32_t position) {
        g_shell->core.dialog_edited(at, position);
        Refresh();
    }

    void OnButton(DialogButton button) override { g_shell->core.dialog_button(button); }

    rust::Vec<DialogPage> pages_;
    // The place of each page's first control among all of them.
    std::vector<std::size_t> first_controls_;
    // Each control's widget, by its place among all the pages', once its page
    // is built.
    std::vector<wxWindow*> widgets_;
    std::vector<Named> named_;
    // The panel of the synthesizer's own settings once their page is built, and
    // each one's widget.
    wxPanel* own_ = nullptr;
    std::vector<wxWindow*> own_widgets_;
};

// Select Synthesizer: one list, whose state Rust holds as it does the settings
// dialog's controls. OK leaves it open until Core has answered.
class SelectDialogWindow : public wxDialog {
public:
    SelectDialogWindow(wxWindow* parent, const SelectDialog& model)
        : wxDialog(parent, wxID_ANY, Text(model.title), wxDefaultPosition, wxDefaultSize,
                   wxDEFAULT_DIALOG_STYLE),
          switching_(Text(model.switching)) {
        auto* outer = new wxBoxSizer(wxVERTICAL);
        outer->Add(new wxStaticText(this, wxID_ANY, Text(model.label)), 0, wxALL, 8);
        choice_ = new wxChoice(this, wxID_ANY);
        SetChoice(choice_, model.options, -1);
        outer->Add(choice_, 0, wxEXPAND | wxALL, 8);
        // Empty, and so not read as the dialog's text, but in a switch.
        status_ = new wxStaticText(this, wxID_ANY, wxEmptyString);
        outer->Add(status_, 0, wxLEFT | wxRIGHT, 8);

        auto* buttons = new wxStdDialogButtonSizer();
        auto* ok = new wxButton(this, wxID_OK, Text(model.ok));
        buttons->AddButton(ok);
        buttons->AddButton(new wxButton(this, wxID_CANCEL, Text(model.cancel)));
        buttons->Realize();
        outer->Add(buttons, 0, wxEXPAND | wxALL, 8);
        // Not passed on to wxDialog's own, which would only hide a modeless
        // dialog. Escape and the close box arrive as a click on Cancel.
        Bind(wxEVT_BUTTON,
             [](wxCommandEvent&) { g_shell->core.select_button(DialogButton::Ok); }, wxID_OK);
        Bind(wxEVT_BUTTON,
             [](wxCommandEvent&) { g_shell->core.select_button(DialogButton::Cancel); },
             wxID_CANCEL);
        choice_->Bind(wxEVT_CHOICE, [this](wxCommandEvent& event) {
            g_shell->core.select_edited(event.GetSelection());
            Refresh();
        });
        ok->SetDefault();
        SetAffirmativeId(wxID_OK);
        SetEscapeId(wxID_CANCEL);
        SetSizer(outer);
        Refresh();
        Centre();
        // The focus is given once, as CategoriesDialog::Start says.
        wxTopLevelWindow::WXSetPendingFocus(choice_);
    }

    // Has the list and the text show what Rust says, touching only what differs.
    void Refresh() {
        const SelectView view = g_shell->core.select_view();
        if (view.has_position && choice_->GetSelection() != view.position) {
            choice_->SetSelection(view.position);
        }
        const wxString status = view.switching ? switching_ : wxString();
        if (status_->GetLabel() != status) {
            status_->SetLabel(status);
            Fit();
        }
    }

private:
    const wxString switching_;
    wxChoice* choice_ = nullptr;
    wxStaticText* status_ = nullptr;
};

// The old app's settings dialog. The Speech and Theme pages apply settings
// live as they change: OK and Apply keep them, Cancel undoes them. The
// Terminal page's wait for OK or Apply, and Cancel drops them.
class SettingsDialogWindow : public CategoriesDialog {
public:
    SettingsDialogWindow(wxWindow* parent, const SettingsDialog& model)
        : CategoriesDialog(parent, model.frame, Categories(model)) {
        for (const verbatim_gui::Category& category : model.categories) {
            kinds_.push_back(category.kind);
        }
        Start(0, false);
    }

    // The active synthesizer changed: the Speech page, if built, follows.
    void SynthesizerChanged() {
        if (speech_ != nullptr) {
            speech_->Rebuild();
        }
    }

    // A Speech page control snaps back to the driver's value.
    void SetSpeechControl(std::uint32_t generation, std::size_t index, std::int32_t value) {
        if (speech_ != nullptr) {
            speech_->SetControl(generation, index, value);
        }
    }

private:
    static std::vector<Category> Categories(const SettingsDialog& model) {
        std::vector<Category> categories;
        for (const verbatim_gui::Category& category : model.categories) {
            categories.push_back(Category{Text(category.name), Text(category.title)});
        }
        return categories;
    }

    void OnButton(DialogButton button) override {
        if (button == DialogButton::Apply) {
            Commit(false);
            return;
        }
        if (button == DialogButton::Cancel) {
            OpenPages().revert_settings();
        } else if (!Commit(true)) {
            return;
        }
        CloseDialog(DialogKind::Settings);
    }

    // OK or Apply: keeps the live changes. False when a theme could not be
    // saved: that is shown in a message box over the dialog, as a
    // synthesizer that could not start is, and the dialog stays open with
    // the Theme page showing the changes that were not saved. The page is
    // brought up to date unless OK is about to close the dialog.
    bool Commit(bool closing) {
        const SettingsCommit commit = OpenPages().commit_settings();
        const bool saved = commit.error.empty();
        if (!saved) {
            {
                const NativeModal box(Text(commit.error_title));
                wxMessageBox(Text(commit.error), Text(commit.error_title),
                             wxOK | wxICON_WARNING, this);
            }
            if (g_shell->shutting_down) {
                return false;
            }
        }
        if (theme_ != nullptr && !(saved && closing)) {
            theme_->Committed();
        }
        return saved;
    }

    wxPanel* BuildPage(std::size_t index, wxWindow* parent) override {
        const CategoryKind kind = kinds_[index];
        if (kind == CategoryKind::Speech) {
            speech_ = new SpeechPanel(parent, this);
            return speech_;
        }
        if (kind == CategoryKind::Theme) {
            theme_ = new ThemePanel(parent, this);
            return theme_;
        }
        if (kind == CategoryKind::Terminal) {
            return new TerminalPanel(parent);
        }
        return new wxPanel(parent);
    }

    SettingsFocus FocusInPages(const wxWindow* focus) const override {
        if (speech_ != nullptr && focus == speech_->change()) {
            return SettingsFocus::ChangeSynthesizer;
        }
        if (speech_ != nullptr && focus == speech_->name()) {
            return SettingsFocus::SynthesizerName;
        }
        if (theme_ != nullptr && focus == theme_->sound()) {
            return SettingsFocus::SoundChoice;
        }
        return SettingsFocus::Other;
    }

    bool ActInPages(SettingsKeyAction action) override {
        if (action == SettingsKeyAction::ChangeSynthesizer && speech_ != nullptr) {
            ClickButton(speech_->change());
            return true;
        }
        if (action == SettingsKeyAction::PlaySound && theme_ != nullptr) {
            theme_->PlaySound();
            return true;
        }
        return false;
    }

    std::vector<CategoryKind> kinds_;
    SpeechPanel* speech_ = nullptr;
    ThemePanel* theme_ = nullptr;
};

// The open settings dialog as one of `Window`'s, or null.
template <typename Window> Window* OpenSettings() {
    return g_shell == nullptr ? nullptr : dynamic_cast<Window*>(g_shell->settings);
}

// A list dialog: a label over a single-selection list, a row of buttons,
// and Cancel. A button runs against the selected item; Enter or a double
// click on an item runs the default button; Escape and the close box
// arrive as a click on Cancel.
class ListDialogWindow : public wxDialog {
public:
    ListDialogWindow(wxWindow* parent, const ListDialog& model)
        : wxDialog(parent, wxID_ANY, Text(model.title), wxDefaultPosition, wxDefaultSize,
                   wxDEFAULT_DIALOG_STYLE),
          default_button_(model.default_button) {
        auto* outer = new wxBoxSizer(wxVERTICAL);
        auto* label = new wxStaticText(this, wxID_ANY, Text(model.label));
        list_ = new wxListBox(this, wxID_ANY, wxDefaultPosition, wxSize(550, 250));
        // The label does not name the list on its own; without a name the
        // list is announced as a bare "list".
        list_->SetName(Text(model.list_name));
        for (const rust::String& item : model.items) {
            list_->Append(Text(item));
        }
        if (model.selection >= 0) {
            list_->SetSelection(model.selection);
        }
        outer->Add(label, 0, wxLEFT | wxALL, 8);
        outer->Add(list_, 1, wxEXPAND | wxALL, 8);

        auto* row = new wxBoxSizer(wxHORIZONTAL);
        for (std::size_t index = 0; index < model.buttons.size(); ++index) {
            auto* button = new wxButton(this, wxID_ANY, Text(model.buttons[index]));
            row->Add(button, 0, wxALL, 5);
            button->Bind(wxEVT_BUTTON, [this, index](wxCommandEvent&) { Activate(index); });
            buttons_.push_back(button);
        }
        auto* cancel = new wxButton(this, wxID_CANCEL, Text(model.cancel));
        row->Add(cancel, 0, wxALL, 5);
        outer->Add(row, 0, wxALIGN_RIGHT | wxALL, 5);

        Bind(wxEVT_BUTTON, [](wxCommandEvent&) { CloseDialog(DialogKind::ShellList); },
             wxID_CANCEL);
        list_->Bind(wxEVT_LISTBOX_DCLICK, [this](wxCommandEvent&) { Activate(default_button_); });
        list_->Bind(wxEVT_KEY_DOWN, [this](wxKeyEvent& event) {
            if (event.GetKeyCode() == WXK_RETURN) {
                Activate(default_button_);
                return;
            }
            event.Skip();
        });
        if (default_button_ < buttons_.size()) {
            buttons_[default_button_]->SetDefault();
        }
        SetEscapeId(wxID_CANCEL);

        SetSizer(outer);
        Fit();
        Centre();
        list_->SetFocus();
    }

private:
    // Runs button `index` against the selected item; with no selection it
    // does nothing.
    void Activate(std::size_t index) {
        if (index >= buttons_.size()) {
            return;
        }
        const int selection = list_->GetSelection();
        if (selection == wxNOT_FOUND) {
            return;
        }
        if (OpenPages().list_button(index, static_cast<std::size_t>(selection))) {
            CloseDialog(DialogKind::ShellList);
        }
    }

    wxListBox* list_ = nullptr;
    std::vector<wxButton*> buttons_;
    std::size_t default_button_;
};

wxDialog* DialogOf(DialogKind kind) {
    if (g_shell == nullptr) {
        return nullptr;
    }
    if (kind == DialogKind::Settings) {
        return g_shell->settings;
    }
    if (kind == DialogKind::ShellList) {
        return g_shell->list;
    }
    if (kind == DialogKind::Select) {
        return g_shell->select;
    }
    return nullptr;
}

// The one way a dialog closes: destroy it, forget it, and tell Rust.
void CloseDialog(DialogKind kind) {
    wxDialog* dialog = DialogOf(kind);
    if (dialog == nullptr) {
        return;
    }
    if (kind == DialogKind::Settings) {
        g_shell->settings = nullptr;
    } else if (kind == DialogKind::Select) {
        g_shell->select = nullptr;
    } else {
        g_shell->list = nullptr;
    }
    dialog->Destroy();
    g_shell->core.dialog_closed(kind);
}

// The GUI thread's terminate handler, which run_event_loop sets: what an
// exception that escapes does on this thread. Every function the bridge
// declares is noexcept on this side, so a throw out of one ends here, and
// App::OnExceptionInMainLoop sends a throw in any event handler here. The
// exception's text, made ASCII since a Rust string must be UTF-8, goes to
// Rust, whose panic the process's hook takes as any panic on a thread that
// does not catch: in Core, the crash handshake, Core's release and a park,
// so the call does not return (bridge.rs). The CRT keeps a terminate
// handler per thread, so this one is the GUI thread's alone.
[[noreturn]] void OnTerminate() noexcept {
    std::string what = "no exception: std::terminate was called directly";
    if (std::exception_ptr current = std::current_exception()) {
        try {
            std::rethrow_exception(current);
        } catch (const std::exception& error) {
            what = error.what();
        } catch (...) {
            what = "an exception of a type not derived from std::exception";
        }
    }
    for (char& character : what) {
        if (static_cast<unsigned char>(character) >= 0x80) {
            character = '?';
        }
    }
    gui_terminated(rust::Str(what.data(), what.size()));
    std::abort();
}

class App : public wxApp {
public:
    explicit App(Shell& shell) : shell_(shell) {}

    // A throw in an event handler, in the main loop or a nested one, a
    // modal dialog's or the popup menu's: called inside wxWidgets' catch,
    // so the terminate handler finds the exception, at once rather than
    // once the throw has been stored and rethrown out of the main loop
    // (Claude, 2026-12-20).
    bool OnExceptionInMainLoop() override {
        std::terminate();
    }

    // The base OnInit only parses the command line, which belongs to Rust.
    bool OnInit() override {
        // Rust decides when the loop ends (shut_down); deleting a dialog or
        // the frame must not end it.
        SetExitOnFrameDelete(false);

        shell_.frame = new HiddenFrame(nullptr, wxID_ANY, shell_.title, wxDefaultPosition,
                                     wxSize(1, 1), wxDEFAULT_FRAME_STYLE | wxFRAME_NO_TASKBAR);
        shell_.frame->Bind(wxEVT_CLOSE_WINDOW, [](wxCloseEvent& event) {
            // Closing the hidden frame hides it; only shutdown lets the
            // default handling destroy it.
            if (g_shell->shutting_down) {
                event.Skip();
            } else if (g_shell->frame != nullptr) {
                g_shell->frame->Hide();
            }
        });
        shell_.frame->Bind(wxEVT_MENU, &OnMenu);
        shell_.menu = BuildMenu();

        shell_.tray = new wxTaskBarIcon;
        // A blank, fully transparent icon: there is no artwork yet.
        wxImage image(16, 16, true);
        image.InitAlpha();
        unsigned char* alpha = image.GetAlpha();
        for (int pixel = 0; pixel < 16 * 16; ++pixel) {
            alpha[pixel] = 0;
        }
        // Shell_NotifyIconW answers only FALSE when the shell refuses the
        // icon; the thread's last error straight after says why. wxWidgets
        // would log the refusal first, which can change that error, so its
        // logging is off around the call.
        bool added = false;
        std::uint32_t refusal = 0;
        {
            wxLogNull quiet;
            added = shell_.tray->SetIcon(wxBitmapBundle(wxBitmap(image)), shell_.tooltip);
            if (!added) {
                refusal = ::GetLastError();
            }
        }
        // Either button pops the menu, as NVDA binds both to onActivate.
        shell_.tray->Bind(wxEVT_TASKBAR_LEFT_DOWN,
                          [](wxTaskBarIconEvent&) { g_shell->core.tray_clicked(); });
        shell_.tray->Bind(wxEVT_TASKBAR_RIGHT_DOWN,
                          [](wxTaskBarIconEvent&) { g_shell->core.tray_clicked(); });

        SetWakeWindow(shell_.frame->GetHWND());
        shell_.core.ready(added, refusal);
        return true;
    }

    int OnExit() override {
        // The loop can end without shut_down, on a replacing instance's
        // WM_QUIT; the frame is destroyed after this.
        SetWakeWindow(nullptr);
        if (shell_.tray != nullptr) {
            shell_.tray->RemoveIcon();
            delete shell_.tray;
            shell_.tray = nullptr;
        }
        delete shell_.menu;
        shell_.menu = nullptr;
        return wxApp::OnExit();
    }

private:
    Shell& shell_;
};

} // namespace

std::int32_t run_event_loop(const GuiCore& core, const ShellText& text) {
    std::set_terminate(&OnTerminate);
    Shell shell(core, text);
    g_shell = &shell;
    // wxEntryStart takes ownership of the application object.
    wxApp::SetInstance(new App(shell));
    char name[] = "verbatim";
    char* argv[] = {name, nullptr};
    int argc = 1;
    // wxEntryStart replaces the process's whole error mode
    // (wxAppConsoleBase::Initialize), so the process's own choice is applied
    // again after it.
    const bool started = wxEntryStart(argc, argv);
    hold_error_mode();
    if (!started) {
        g_shell = nullptr;
        return -1;
    }
    // An exception out of the loop leaves this function, which is noexcept
    // to Rust, so it reaches the terminate handler.
    std::int32_t code = -1;
    bool initialized = wxTheApp->CallOnInit();
    if (initialized) {
        code = wxTheApp->OnRun();
    }
    if (initialized) {
        wxTheApp->OnExit();
    }
    wxEntryCleanup();
    g_shell = nullptr;
    return code;
}

void wake_event_loop() {
    std::lock_guard<std::mutex> lock(g_wake_mutex);
    if (g_wake_window != nullptr) {
        ::PostMessageW(g_wake_window, kWakeMessage, 0, 0);
    }
}

std::size_t frame_handle() {
    if (g_shell == nullptr || g_shell->frame == nullptr) {
        return 0;
    }
    return reinterpret_cast<std::size_t>(g_shell->frame->GetHWND());
}

void show_frame() {
    if (g_shell != nullptr && g_shell->frame != nullptr) {
        g_shell->frame->Show(true);
        g_shell->frame->Raise();
    }
}

void hide_frame() {
    if (g_shell != nullptr && g_shell->frame != nullptr) {
        g_shell->frame->Hide();
    }
}

bool pop_menu(PopAt at) {
    if (g_shell == nullptr || g_shell->frame == nullptr || g_shell->menu == nullptr) {
        return false;
    }
    // NVDA's showGui: the menu pops at the pointer, so the pointer is first
    // moved to the centre of the desktop window's rectangle.
    if (at == PopAt::CentreOfDesktop) {
        RECT desktop;
        if (::GetWindowRect(::GetDesktopWindow(), &desktop)) {
            ::SetCursorPos(desktop.left + (desktop.right - desktop.left) / 2,
                           desktop.top + (desktop.bottom - desktop.top) / 2);
        }
    }
    // The default position is the pointer's, as NVDA's onActivate pops it.
    return g_shell->frame->PopupMenu(g_shell->menu);
}

void open_pages_dialog(const PagesDialog& dialog) {
    if (g_shell == nullptr || g_shell->settings != nullptr) {
        return;
    }
    g_shell->settings = new PagesDialogWindow(g_shell->frame, dialog);
    g_shell->settings->Show(true);
}

void open_select_dialog(const SelectDialog& dialog) {
    if (g_shell == nullptr || g_shell->select != nullptr) {
        return;
    }
    g_shell->select = new SelectDialogWindow(g_shell->frame, dialog);
    g_shell->select->Show(true);
}

void refresh_dialog() {
    if (auto* window = OpenSettings<PagesDialogWindow>()) {
        window->Refresh();
    }
    if (g_shell != nullptr && g_shell->select != nullptr) {
        g_shell->select->Refresh();
    }
}

void rebuild_own_controls() {
    if (auto* window = OpenSettings<PagesDialogWindow>()) {
        window->RebuildOwn();
    }
}

void focus_categories() {
    if (auto* window = OpenSettings<PagesDialogWindow>()) {
        window->FocusCategories();
    }
}

void close_dialog(DialogKind dialog) {
    CloseDialog(dialog);
}

void show_failure(const FailureBox& failure) {
    if (g_shell == nullptr || g_shell->shutting_down) {
        return;
    }
    wxWindow* parent = g_shell->frame;
    if (failure.over == BoxOver::Settings && g_shell->settings != nullptr) {
        parent = g_shell->settings;
    } else if (failure.over == BoxOver::Select && g_shell->select != nullptr) {
        parent = g_shell->select;
    }
    const wxString caption = Text(failure.title);
    const NativeModal box(caption);
    wxMessageBox(Text(failure.text), caption,
                 wxOK | (failure.warning ? wxICON_WARNING : wxICON_ERROR), parent);
}

bool ask_question(rust::Str title, rust::Str text) {
    if (g_shell == nullptr || g_shell->shutting_down || g_shell->settings == nullptr) {
        return false;
    }
    const bool yes =
        AskYesNo(g_shell->settings, wxString::FromUTF8(title.data(), title.size()),
                 wxString::FromUTF8(text.data(), text.size()), wxYES_DEFAULT | wxICON_WARNING);
    return yes && !g_shell->shutting_down;
}

void open_settings_dialog(const SettingsDialog& dialog) {
    if (g_shell == nullptr || g_shell->settings != nullptr) {
        return;
    }
    g_shell->settings = new SettingsDialogWindow(g_shell->frame, dialog);
    g_shell->settings->Show(true);
}

void open_list_dialog(const ListDialog& dialog) {
    if (g_shell == nullptr || g_shell->list != nullptr) {
        return;
    }
    g_shell->list = new ListDialogWindow(g_shell->frame, dialog);
    g_shell->list->Show(true);
}

std::size_t dialog_handle(DialogKind dialog) {
    wxDialog* window = DialogOf(dialog);
    return window == nullptr ? 0 : reinterpret_cast<std::size_t>(window->GetHWND());
}

void raise_dialog(DialogKind dialog) {
    if (wxDialog* window = DialogOf(dialog)) {
        window->Raise();
    }
}

void focus_dialog(DialogKind dialog) {
    if (wxDialog* window = DialogOf(dialog)) {
        window->SetFocus();
    }
}

void synthesizer_switched(const SynthesizerSwitch& outcome) {
    if (g_shell == nullptr || g_shell->shutting_down) {
        return;
    }
    wxDialog* picker = g_shell->picker_status != nullptr ? g_shell->modal : nullptr;
    if (picker != nullptr) {
        g_shell->picker_status->SetLabel(wxEmptyString);
    }
    if (outcome.switched) {
        if (auto* settings = OpenSettings<SettingsDialogWindow>()) {
            settings->SynthesizerChanged();
        }
        if (picker != nullptr) {
            picker->EndModal(wxID_OK);
        }
        return;
    }
    wxWindow* parent = picker;
    if (parent == nullptr) {
        parent = g_shell->settings != nullptr ? static_cast<wxWindow*>(g_shell->settings)
                                              : static_cast<wxWindow*>(g_shell->frame);
    }
    const NativeModal box(Text(outcome.error_title));
    wxMessageBox(Text(outcome.error), Text(outcome.error_title), wxOK | wxICON_WARNING, parent);
}

void show_message(rust::Str title, rust::Str text) {
    if (g_shell == nullptr || g_shell->shutting_down) {
        return;
    }
    const NativeModal box(wxString::FromUTF8(title.data(), title.size()));
    wxMessageBox(wxString::FromUTF8(text.data(), text.size()),
                 wxString::FromUTF8(title.data(), title.size()), wxOK | wxICON_EXCLAMATION,
                 g_shell->frame);
}

std::size_t raise_message_boxes() {
    if (g_shell == nullptr || g_shell->message_boxes.empty()) {
        return 0;
    }
    for (HWND box : g_shell->message_boxes) {
        ::SetWindowPos(box, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
    }
    return reinterpret_cast<std::size_t>(g_shell->message_boxes.back());
}

void set_speech_control(std::uint32_t generation, std::size_t control, std::int32_t value) {
    if (auto* settings = OpenSettings<SettingsDialogWindow>()) {
        settings->SetSpeechControl(generation, control, value);
    }
}

void shut_down() {
    if (g_shell == nullptr) {
        return;
    }
    g_shell->shutting_down = true;
    SetWakeWindow(nullptr);
    EndNativeModalLoops();
    if (g_shell->modal != nullptr) {
        g_shell->modal->EndModal(wxID_CANCEL);
    }
    if (g_shell->tray != nullptr) {
        g_shell->tray->RemoveIcon();
    }
    for (wxDialog* dialog : {static_cast<wxDialog*>(g_shell->settings),
                             static_cast<wxDialog*>(g_shell->list),
                             static_cast<wxDialog*>(g_shell->select)}) {
        if (dialog != nullptr) {
            dialog->Destroy();
        }
    }
    g_shell->settings = nullptr;
    g_shell->list = nullptr;
    g_shell->select = nullptr;
    if (g_shell->frame != nullptr) {
        g_shell->frame->Close(true);
        g_shell->frame = nullptr;
    }
    // Shutdown can arrive inside a nested loop, a modal dialog's or a
    // native one's, where ExitMainLoop does nothing because the main loop
    // is not the one running; each nested loop was ended above, and
    // ScheduleExit ends the main loop once they have returned.
    // Shutdown arrives only from the running event loop, so the main loop
    // exists; anything else is a logic bug, which must not leave Verbatim
    // running.
    wxEventLoopBase* main_loop = wxTheApp->GetMainLoop();
    if (main_loop == nullptr) {
        std::abort();
    }
    main_loop->ScheduleExit(0);
}

void throw_in_gui(GuiThrow at) {
    switch (at) {
    case GuiThrow::Now:
        throw std::runtime_error("thrown on purpose in a C++ function Rust calls");
    case GuiThrow::InHandler:
        wxTheApp->CallAfter(
            [] { throw std::runtime_error("thrown on purpose in an event handler"); });
        return;
    case GuiThrow::InModal:
        wxTheApp->CallAfter([] {
            wxDialog dialog(g_shell->frame, wxID_ANY, "Verbatim");
            dialog.CallAfter([] {
                // Said only where it is so, which the test asserts.
                if (wxEventLoopBase::GetActive() == wxTheApp->GetMainLoop()) {
                    throw std::runtime_error("thrown on purpose in the main loop, not a modal's");
                }
                throw std::runtime_error("thrown on purpose in a modal dialog's loop");
            });
            dialog.ShowModal();
        });
        return;
    case GuiThrow::InPopupMenu:
        // Runs inside the menu's loop as it opens, which the caller then
        // pops.
        g_shell->frame->Bind(wxEVT_MENU_OPEN, [](wxMenuEvent&) {
            GUITHREADINFO info = {};
            info.cbSize = sizeof(info);
            if (!::GetGUIThreadInfo(::GetCurrentThreadId(), &info) ||
                (info.flags & GUI_POPUPMENUMODE) == 0) {
                throw std::runtime_error("thrown on purpose with no popup menu up");
            }
            throw std::runtime_error("thrown on purpose in the popup menu's loop");
        });
        return;
    }
}

} // namespace verbatim_gui
