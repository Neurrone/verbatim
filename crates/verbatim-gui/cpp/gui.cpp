// The C++ half of Verbatim's GUI: wxWidgets widgets and their wiring, and
// nothing else. Rust owns main, the event loop's lifetime, and every
// decision: which dialogs open, what a key does, what a setting change sets.
// This file builds widgets from the page models Rust hands over (the shared
// structs in crates/verbatim-gui/src/bridge.rs) and calls the opaque
// GuiCore when the user acts on the menu, the tray icon, the frame or a
// dialog.
//
// Threading: everything here runs on the GUI thread, except
// wake_event_loop, which any thread may call. It posts kWakeMessage to the
// hidden frame, whose window procedure calls GuiCore::drain, guarded by a
// mutex and the frame's handle, which shut_down and OnExit clear, so a wake
// after the loop has ended does nothing. A posted window message, not
// wxApp::CallAfter: every modal loop on the thread dispatches it, the
// native ones too (a tracked menu, a message box), whereas
// CallAfter only sets an event object that wxWidgets' own loop waits on, so
// inside a native loop its call waited for some other message to arrive.
//
// Reentrancy: popping the menu and showing a message box or a modal dialog
// run nested event loops, inside which Rust may be called again (a menu
// choice, a drained command). Rust takes care never to hold a borrow across
// a call into this file; here, state is re-read after every nested loop.
//
// Encoding: narrow string literals stay ASCII. Text from Rust is UTF-8 and
// always goes through Text(), never through wxString's narrow constructor,
// which would read it in the ANSI code page.

#include <wx/wx.h>
#include <wx/access.h>
#include <wx/display.h>
#include <wx/evtloop.h>
#include <wx/listctrl.h>
#include <wx/spinctrl.h>
#include <wx/taskbar.h>
#include <wx/weakref.h>
#include <wx/msw/private.h>
#include <wx/msw/private/comptr.h>
#include <wx/msw/private/metrics.h>
#include <wx/msw/wrapcctl.h>

#include <oleacc.h>

#include <chrono>
#include <cstddef>
#include <cstdlib>
#include <cstdint>
#include <cwchar>
#include <exception>
#include <functional>
#include <mutex>
#include <optional>
#include <stdexcept>
#include <string>
#include <utility>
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

// The id of the menu's first row, above wxWidgets' own range so that none collides
// with it. Each row's is further by its place.
constexpr int kMenuFirst = wxID_HIGHEST + 1001;

// The message wake_event_loop posts to the hidden frame. WM_APP's range is
// the application's own, and wxWidgets posts nothing in it to a frame.
constexpr UINT kWakeMessage = WM_APP + 1;

// A Yes/No question in a native message box, while it is shown: the
// window it is owned by and its title, by which shutdown finds it.
struct NativeQuestion {
    HWND owner;
    wxString title;
};

class PagesDialogWindow;
class SelectDialogWindow;

// The GUI's widgets, alive for one run of the event loop.
struct Shell {
    explicit Shell(const GuiCore& core_, const ShellText& text)
        : core(core_), title(Text(text.title)), tooltip(Text(text.tooltip)),
          menu_rows(text.menu) {}

    const GuiCore& core;
    wxString title;
    wxString tooltip;
    // The menu's rows, which the caller of run_event_loop keeps.
    const rust::Vec<MenuRow>& menu_rows;
    // The hidden main frame: the dialogs' parent and the single-instance
    // rendezvous window, found by its title.
    wxFrame* frame = nullptr;
    wxTaskBarIcon* tray = nullptr;
    // The menu Verbatim+V pops from the frame.
    wxMenu* menu = nullptr;
    PagesDialogWindow* settings = nullptr;
    // Over the settings dialog, which is disabled while it is open; none without it.
    SelectDialogWindow* select = nullptr;
    // The question AskYesNo has up, if any.
    const NativeQuestion* question = nullptr;
    // The windows of the message boxes up, oldest first.
    std::vector<HWND> message_boxes;
    bool shutting_down = false;
};

// GUI thread only. Set for the duration of run_event_loop.
Shell* g_shell = nullptr;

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
//   that reason (msgdlg.cpp, MSWCommonTaskDialogInit), and a file dialog.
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

// The Verbatim menu, as Rust's rows give it.
wxMenu* BuildMenu() {
    auto* menu = new wxMenu;
    // The menu, then each submenu begun and not ended.
    std::vector<wxMenu*> menus{menu};
    int id = kMenuFirst;
    for (const MenuRow& row : g_shell->menu_rows) {
        if (row.kind == MenuRowKind::Item) {
            menus.back()->Append(id, Text(row.label));
        } else if (row.kind == MenuRowKind::Separator) {
            menus.back()->AppendSeparator();
        } else if (row.kind == MenuRowKind::Submenu) {
            auto* submenu = new wxMenu;
            menus.back()->AppendSubMenu(submenu, Text(row.label));
            menus.push_back(submenu);
        } else if (row.kind == MenuRowKind::SubmenuEnds && menus.size() > 1) {
            menus.pop_back();
        } else {
            // Rust gives nothing else; another is a logic bug, which must
            // not leave Verbatim running.
            std::abort();
        }
        ++id;
    }
    return menu;
}

void OnMenu(wxCommandEvent& event) {
    const int place = event.GetId() - kMenuFirst;
    if (place >= 0 && static_cast<std::size_t>(place) < g_shell->menu_rows.size()) {
        g_shell->core.menu_chosen(static_cast<std::size_t>(place));
    } else {
        event.Skip();
    }
}

void ClickButton(wxButton* button) {
    wxCommandEvent click(wxEVT_BUTTON, button->GetId());
    click.SetEventObject(button);
    button->Command(click);
}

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

// Does `act`, which may move the focus from inside an event's handler, where no call
// but the event loop's is being recorded: Rust runs it as a recorded call of its own.
void MoveFocus(FocusMove why, std::size_t place, std::function<void()> act) {
    g_shell->core.move_focus(why, place, FocusAct(std::move(act)));
}

// Enables or disables `window`, the control at `place` among those `why` names. One
// disabled while it has the focus hands the focus to `fallback` first, so the focus
// never rests on a control that cannot be used.
void EnableKeepingFocus(wxWindow* window, FocusMove why, std::size_t place, bool enabled,
                        wxWindow* fallback) {
    if (!enabled && wxWindow::FindFocus() == window) {
        MoveFocus(why, place, [&] {
            fallback->SetFocus();
            window->Enable(false);
        });
        return;
    }
    window->Enable(enabled);
}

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

// A check box that stays one to a screen reader in dark mode, where wxWidgets
// draws it itself: Windows then takes the window for a button with no state,
// and tells of no change of it. What Windows gives is used in light mode.
class CheckBox : public wxCheckBox {
public:
    using wxCheckBox::wxCheckBox;

protected:
    void DoSet3StateValue(wxCheckBoxState value) override {
        const bool changes = value != DoGet3StateValue();
        wxCheckBox::DoSet3StateValue(value);
        if (changes && MSWIsOwnerDrawn()) {
            wxAccessible::NotifyEvent(wxACC_EVENT_OBJECT_STATECHANGE, this, wxOBJID_CLIENT,
                                      wxACC_SELF);
        }
    }

    // Windows draws the box again, and was told of no state while it did not.
    // wxWidgets' own sets the state it already has, which does nothing.
    void MSWOnButtonResetOwnerDrawn() override {
        ::SendMessageW(GetHWND(), BM_SETCHECK, Get3StateValue(), 0);
    }
};

// A check box's description, with its role and state where wxWidgets draws it,
// as wxWidgets' own accessible object, which this replaces, gives them
// (wx/msw/private/accessible.h, wxOwnerDrawnAccessible).
class CheckBoxAccessible : public Described {
public:
    CheckBoxAccessible(CheckBox* check, const wxString& description)
        : Described(check, description, What::Control), check_(check) {}

    wxAccStatus GetRole(int childId, wxAccRole* role) override {
        if (childId != wxACC_SELF || !check_->MSWIsOwnerDrawn()) {
            return wxACC_NOT_IMPLEMENTED;
        }
        *role = wxROLE_SYSTEM_CHECKBUTTON;
        return wxACC_OK;
    }

    wxAccStatus GetState(int childId, long* state) override {
        if (childId != wxACC_SELF || !check_->MSWIsOwnerDrawn()) {
            return wxACC_NOT_IMPLEMENTED;
        }
        *state = (check_->IsEnabled() ? 0 : wxACC_STATE_SYSTEM_UNAVAILABLE) |
                 (check_->IsShown() ? 0 : wxACC_STATE_SYSTEM_INVISIBLE) |
                 (check_->IsFocusable() ? wxACC_STATE_SYSTEM_FOCUSABLE : 0) |
                 (check_->HasFocus() ? wxACC_STATE_SYSTEM_FOCUSED : 0) |
                 (check_->GetValue() ? wxACC_STATE_SYSTEM_CHECKED : 0);
        return wxACC_OK;
    }

private:
    CheckBox* check_;
};

// Gives each item of a list of check boxes its role and state, as NVDA's own
// lists do (nvda/source/gui/nvdaControls.py, ListCtrlAccessible), and the list itself its
// description, which is said as the focus enters it.
class CheckListAccessible : public Described {
public:
    CheckListAccessible(wxCheckListBox* list, const wxString& description)
        : Described(list, description, What::Control), list_(list) {}

    wxAccStatus GetRole(int childId, wxAccRole* role) override {
        if (childId == wxACC_SELF) {
            return wxACC_NOT_IMPLEMENTED;
        }
        *role = wxROLE_SYSTEM_CHECKBUTTON;
        return wxACC_OK;
    }

    wxAccStatus GetState(int childId, long* state) override {
        if (childId == wxACC_SELF) {
            return wxACC_NOT_IMPLEMENTED;
        }
        const int item = childId - 1;
        if (item < 0 || item >= static_cast<int>(list_->GetCount())) {
            return wxACC_INVALID_ARG;
        }
        *state = wxACC_STATE_SYSTEM_SELECTABLE | wxACC_STATE_SYSTEM_FOCUSABLE;
        if (list_->IsChecked(static_cast<unsigned int>(item))) {
            *state |= wxACC_STATE_SYSTEM_CHECKED;
        }
        if (list_->IsSelected(item)) {
            *state |= wxACC_STATE_SYSTEM_SELECTED;
            // The selected item is the focused one while the list has the focus.
            if (list_->HasFocus()) {
                *state |= wxACC_STATE_SYSTEM_FOCUSED;
            }
        }
        return wxACC_OK;
    }

private:
    wxCheckListBox* list_;
};

// A dialog of categories, after NVDA's MultiCategorySettingsDialog: a
// category list on the left swaps the category's page on the right, which is
// built the first time it is shown; OK, Cancel, and Apply sit along the
// bottom. What the pages hold and what the buttons do is a derived class's.
class CategoriesDialog : public wxDialog {
protected:
    struct Category {
        wxString name;
        wxString title;
        wxPanel* panel = nullptr;
    };

    CategoriesDialog(wxWindow* parent, const DialogFrame& words, std::vector<Category> categories)
        : wxDialog(parent, wxID_ANY, wxString(), wxDefaultPosition, wxDefaultSize,
                   wxDEFAULT_DIALOG_STYLE | wxRESIZE_BORDER | wxMAXIMIZE_BOX | wxMINIMIZE_BOX),
          categories_(std::move(categories)) {
        // Ours are larger than NVDA's, to hold the explanations. Neither passes
        // the screen the dialog opens on, which at 200 per cent can be lower.
        const wxSize screen = wxDisplay(this).GetClientArea().GetSize();
        const auto fitting = [&](int width, int height) {
            wxSize size = FromDIP(wxSize(width, height));
            size.DecTo(screen);
            return size;
        };
        SetMinSize(fitting(660, 360));
        SetSize(fitting(880, 620));

        auto* outer = new wxBoxSizer(wxVERTICAL);
        auto* content = new wxBoxSizer(wxHORIZONTAL);

        // The label comes before the list, so the list is named by it.
        auto* left = new wxBoxSizer(wxVERTICAL);
        auto* label = new wxStaticText(this, wxID_ANY, Text(words.categories_label));
        list_ = new wxListCtrl(this, wxID_ANY, wxDefaultPosition, FromDIP(wxSize(150, 10)),
                               wxLC_REPORT | wxLC_SINGLE_SEL | wxLC_NO_HEADER);
        list_->InsertColumn(0, wxString(), wxLIST_FORMAT_LEFT,
                            list_->GetClientSize().GetWidth());
        for (std::size_t index = 0; index < categories_.size(); ++index) {
            list_->InsertItem(static_cast<long>(index), categories_[index].name);
        }
        left->Add(label, 0, wxALL, 5);
        left->Add(list_, 1, wxEXPAND | wxALL, 5);
        content->Add(left, 0, wxEXPAND | wxALL, 0);

        // It scrolls where a page does not fit, and to the control that takes the focus,
        // as NVDA's does.
        container_ = new wxScrolledWindow(this);
        container_->SetScrollRate(FromDIP(20), FromDIP(20));
        container_->SetMinSize(wxSize(1, 1));
        container_->Bind(wxEVT_CHILD_FOCUS, [this](wxChildFocusEvent& event) {
            event.Skip();
            ScrollToFocus();
        });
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
        CentreOnScreen();

        list_->Bind(wxEVT_LIST_ITEM_SELECTED, [this](wxListEvent& event) {
            if (event.GetIndex() >= 0) {
                const auto index = static_cast<std::size_t>(event.GetIndex());
                MoveFocus(FocusMove::Category, index, [&] { ActivateCategory(index, false); });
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

    // Lays the page shown out again, and has it scroll by the height it now needs.
    void FitPage() {
        container_->FitInside();
        container_->Layout();
    }

    // An activation gives the focus back to the control that had it last.
    WXLRESULT MSWWindowProc(WXUINT message, WXWPARAM wParam, WXLPARAM lParam) override {
        if (message == WM_SYSCOMMAND && (wParam & 0xfff0) == SC_RESTORE && !IsIconized()) {
            // As a maximized dialog is restored, wxWidgets gives the focus to the
            // control that had it at the last activation, and not to the one that has it.
            wxWindow* const focus = wxWindow::FindFocus();
            if (focus != nullptr && IsDescendant(focus)) {
                // Not the dialog's own, as Start says.
                wxTopLevelWindow::WXSetPendingFocus(focus);
            }
        }
        if (message != WM_ACTIVATE) {
            return wxDialog::MSWWindowProc(message, wParam, lParam);
        }
        activated_by_click_ = LOWORD(wParam) == WA_CLICKACTIVE;
        const WXLRESULT result = wxDialog::MSWWindowProc(message, wParam, lParam);
        activated_by_click_ = false;
        return result;
    }

private:
    // Scrolls until the focused control of the page is seen, with the label before it
    // and the text after it where they fit too, since Tab stops at neither. wxWidgets'
    // own (wxScrollHelperBase::HandleOnChildFocus) passes over what is in a panel, as
    // every page is.
    void ScrollToFocus() {
        wxWindow* const focus = wxWindow::FindFocus();
        // A click is on what is seen already, and would be lost by moving it.
        if (focus == nullptr || focus->GetParent() == container_ ||
            !container_->IsDescendant(focus) || IsFromClick()) {
            return;
        }
        const auto place = [this](const wxWindow* window) {
            return wxRect(container_->ScreenToClient(window->GetScreenPosition()),
                          window->GetSize());
        };
        const wxSize view = container_->GetClientSize();
        wxRect seen = place(focus);
        wxRect with_texts = seen;
        const auto add_texts = [&](wxWindow* (wxWindow::*next)() const) {
            const wxWindow* text = (focus->*next)();
            while (text != nullptr && !text->AcceptsFocusFromKeyboard()) {
                if (text->IsShown()) {
                    with_texts.Union(place(text));
                }
                text = (text->*next)();
            }
        };
        add_texts(&wxWindow::GetPrevSibling);
        add_texts(&wxWindow::GetNextSibling);
        if (with_texts.height <= view.y) {
            seen.y = with_texts.y;
            seen.height = with_texts.height;
        }
        // The steps to move by, up or left where negative: the start is seen, whatever
        // the end comes to.
        const auto steps = [](int start, int size, int room, int step) {
            if (start < 0) {
                return (start - step + 1) / step;
            }
            const int past = std::min(start + size - room, start);
            return past > 0 ? std::min((past + step - 1) / step, start / step) : 0;
        };
        int across = 0;
        int down = 0;
        container_->GetScrollPixelsPerUnit(&across, &down);
        const wxPoint at = container_->GetViewStart();
        container_->Scroll(at.x + steps(seen.x, seen.width, view.x, across),
                           at.y + steps(seen.y, seen.height, view.y, down));
    }

    // Whether the message being handled, which gave the focus, comes from a press of
    // the mouse. Windows activates a dialog before its thread has the press. The
    // button may be up again by now, so this asks for its state at that message, not
    // at this moment as wxGetMouseState does. Either button, since the user may have
    // swapped them.
    bool IsFromClick() const {
        const auto pressed = [](int button) { return ::GetKeyState(button) < 0; };
        return activated_by_click_ || pressed(VK_LBUTTON) || pressed(VK_RBUTTON);
    }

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
        Layout();
        FitPage();
        container_->Scroll(0, 0);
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
        const std::size_t next = next_category(selected_, categories_.size(), forward);
        MoveFocus(FocusMove::Category, next, [&] {
            const bool list_had_focus = list_->HasFocus();
            if (!list_had_focus) {
                list_->SetFocus();
            }
            ActivateCategory(next, true);
            if (!list_had_focus) {
                categories_[selected_].panel->SetFocus();
            }
        });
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
    wxScrolledWindow* container_ = nullptr;
    wxBoxSizer* container_sizer_ = nullptr;
    wxButton* ok_ = nullptr;
    wxButton* cancel_ = nullptr;
    wxButton* apply_ = nullptr;
    // While the dialog handles its activation by a click, before the press is.
    bool activated_by_click_ = false;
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

// A number typed in a field. Its description is the text field's, which has the focus: an
// accessible object of the control's own would be that of the arrows beside it
// (crates/verbatim-gui/src/description.rs).
class TypedNumber : public wxSpinCtrl {
public:
    TypedNumber(wxWindow* parent, const rust::String& explains)
        : wxSpinCtrl(parent, wxID_ANY) {
        if (!explains.empty()) {
            const auto field = reinterpret_cast<std::size_t>(MSWGetFocusHWND());
            description_.emplace(g_shell->core.describe_field(field, explains));
        }
    }

private:
    // Goes before the field does, which the base class destroys.
    std::optional<rust::Box<FieldDescription>> description_;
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
// (crates/deterministic/verbatim-settings/src/pages.rs), and Rust holds each control's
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
        explained_.resize(first);
        Start(model.first, model.focus_page);
    }

    // What Apply asked for is kept: moves the focus to the list of categories,
    // where it is still where it was at Apply. An answer can come long after, once
    // the user has gone to another control or window, whose keys it would take.
    void FocusCategories() {
        if (applied_from_ != nullptr && wxWindow::FindFocus() == applied_from_) {
            list()->SetFocus();
        }
        applied_from_ = nullptr;
    }

    // Has each widget that is built show what Rust says, touching only what
    // differs, so that a focused one is not announced again.
    void Refresh() {
        const rust::Vec<ControlView> views = g_shell->core.dialog_views();
        ShowViews(widgets_, FocusMove::Disabled, views);
        ShowOnPages(views);
        for (const CheckList& list : check_lists_) {
            ShowChecks(list, views);
        }
        if (own_ != nullptr) {
            ShowViews(own_widgets_, FocusMove::OwnDisabled, g_shell->core.own_views());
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
        // That is wxWidgets' order alone. Windows', which object navigation goes by,
        // has a new window last.
        ::SetWindowPos(own_->GetHWND(), old->GetHWND(), 0, 0, 0, 0,
                       SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        Refresh();
        // Before the focus, which scrolls the page by where its control is.
        page->Layout();
        FitPage();
        wxWindow* first = own_widgets_.empty() ? list() : own_widgets_.front();
        if (had_focus) {
            first->SetFocus();
        } else if (had_last) {
            // Not the dialog's own, as Start says.
            wxTopLevelWindow::WXSetPendingFocus(first);
        }
        old->Destroy();
    }

private:
    using OnEdit = std::function<void(std::int32_t)>;

    // A field that names what is chosen, with what it can name.
    struct Named {
        wxTextCtrl* field;
        wxButton* button;
        std::vector<wxString> names;
    };

    // A list of check boxes, with the place of its first among all the controls.
    struct CheckList {
        wxCheckListBox* box;
        std::size_t first;
    };

    // Has each check box of `list` show its view.
    void ShowChecks(const CheckList& list, const rust::Vec<ControlView>& views) const {
        const std::size_t count = list.box->GetCount();
        // No views once the dialog's state has ended.
        if (views.size() < list.first + count) {
            return;
        }
        bool available = false;
        for (std::size_t item = 0; item < count; ++item) {
            const ControlView& view = views[list.first + item];
            const auto at = static_cast<unsigned int>(item);
            if (view.has_position && list.box->IsChecked(at) != (view.position != 0)) {
                list.box->Check(at, view.position != 0);
            }
            available = available || view.available;
        }
        if (list.box->IsThisEnabled() != available) {
            EnableKeepingFocus(list.box, FocusMove::Disabled, list.first, available,
                               this->list());
        }
    }

    // Has each of `widgets` that is built show its view. One that is disabled gives up the
    // focus for the reason `disabled`, which says whose controls they are.
    void ShowViews(const std::vector<wxWindow*>& widgets, FocusMove disabled,
                   const rust::Vec<ControlView>& views) {
        // No views once the dialog's state has ended.
        for (std::size_t index = 0; index < views.size() && index < widgets.size(); ++index) {
            wxWindow* widget = widgets[index];
            const ControlView& view = views[index];
            if (widget == nullptr) {
                continue;
            }
            if (view.has_position) {
                ShowPosition(widget, view.position);
            }
            if (widget->IsThisEnabled() != view.available) {
                EnableKeepingFocus(widget, disabled, index, view.available, list());
            }
        }
    }

    // Has each control that is built on its page or not, as its view says, with what
    // explains it, and the page laid out for it. One that goes does not have the focus,
    // since its view also disables it, which ShowViews does first.
    void ShowOnPages(const rust::Vec<ControlView>& views) {
        // No views once the dialog's state has ended.
        for (std::size_t index = 0; index < views.size() && index < widgets_.size(); ++index) {
            wxWindow* widget = widgets_[index];
            const bool shown = views[index].shown;
            if (widget == nullptr || widget->IsShown() == shown) {
                continue;
            }
            widget->Show(shown);
            if (explained_[index] != nullptr) {
                explained_[index]->Show(shown);
            }
            widget->GetParent()->Layout();
            FitPage();
        }
    }

    static std::vector<Category> Categories(const PagesDialog& model) {
        std::vector<Category> categories;
        for (const DialogPage& page : model.pages) {
            categories.push_back(Category{Text(page.name), Text(page.title)});
        }
        return categories;
    }

    void ShowPosition(wxWindow* widget, std::int32_t position) const {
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
        wxString about = Text(page.about);
        if (page.lists_devices) {
            DevicesShown shown = g_shell->core.list_audio_devices();
            devices_ = std::move(shown.names);
            if (!shown.not_listed.empty()) {
                about += (about.empty() ? "" : "\n") + Text(shown.not_listed);
            }
        }
        panel->SetAccessible(new Described(panel, about, Described::What::Page));
        auto* sizer = new wxBoxSizer(wxVERTICAL);
        panel->SetSizer(sizer);
        ShowText(panel, sizer, about);
        std::size_t at = first_controls_[index];
        for (const DialogPart& part : page.parts) {
            if (part.kind == PartKind::OfSynthesizer) {
                BuildOwn(panel);
                sizer->Add(own_, 0, wxEXPAND);
                continue;
            }
            if (part.kind == PartKind::CheckList) {
                BuildCheckList(panel, sizer, part, at);
                at += part.controls.size();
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
        explained_[at] = ShowText(parent, sizer, Text(control.explains));
        return widget;
    }

    // Shows `text` next in `sizer`: the window it is in, or null where it is empty.
    static wxWindow* ShowText(wxWindow* parent, wxSizer* sizer, const wxString& text) {
        if (text.empty()) {
            return nullptr;
        }
        auto* shown = new ShownText(parent, text);
        sizer->Add(shown, 0, wxEXPAND | wxALL, 3);
        return shown;
    }

    // Builds the list of check boxes `part`, whose first is at `at` among all.
    void BuildCheckList(wxWindow* parent, wxSizer* sizer, const DialogPart& part,
                        std::size_t at) {
        sizer->Add(new wxStaticText(parent, wxID_ANY, Text(part.title)), 0, wxLEFT | wxTOP, 3);
        auto* box = new wxCheckListBox(parent, wxID_ANY);
        for (const DialogControl& check : part.controls) {
            box->Append(Text(check.name));
        }
        if (box->GetCount() > 0) {
            box->SetSelection(0);
        }
        const wxString explains = Text(part.explains);
        box->SetAccessible(new CheckListAccessible(box, explains));
        sizer->Add(box, 0, wxEXPAND | wxALL, 3);
        ShowText(parent, sizer, explains);
        box->Bind(wxEVT_CHECKLISTBOX, [this, box, at](wxCommandEvent& event) {
            const auto item = static_cast<unsigned int>(event.GetInt());
            Edited(at + item, box->IsChecked(item) ? 1 : 0);
        });
        check_lists_.push_back(CheckList{box, at});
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
            ShowText(panel, sizer, Text(controls[place].explains));
        }
    }

    // A read-only field that names what is chosen, and beside it the button that
    // opens where it is changed. The group they are in is all that names the field,
    // as in NVDA.
    wxWindow* BuildNamed(wxWindow* parent, wxSizer* sizer, const DialogControl& control,
                         std::size_t at) {
        auto* row = new wxBoxSizer(wxHORIZONTAL);
        auto* field = new NameField(parent);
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
            auto* check = new CheckBox(parent, wxID_ANY, Text(control.label));
            // A check box has no separate label to be named by; without
            // a name it is announced by wxWidgets' default, "check".
            check->SetName(Text(control.name));
            check->SetAccessible(new CheckBoxAccessible(check, explains));
            sizer->Add(check, 0, wxALL, 3);
            check->Bind(wxEVT_CHECKBOX, [edited](wxCommandEvent& event) {
                edited(event.IsChecked() ? 1 : 0);
            });
            return check;
        }
        sizer->Add(new wxStaticText(parent, wxID_ANY, Text(control.label)), 0, wxLEFT | wxTOP, 3);
        if (control.kind == ControlKind::Choice || control.kind == ControlKind::AudioDevices) {
            auto* choice = new wxChoice(parent, wxID_ANY);
            SetChoice(choice,
                      control.kind == ControlKind::Choice ? control.options : devices_, -1);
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
            auto* typed = new TypedNumber(parent, control.explains);
            typed->SetRange(control.least, control.most);
            sizer->Add(typed, 0, wxALL, 3);
            // All of it is selected as the focus comes, so that typing replaces it,
            // as in NVDA's (nvdaControls.py, SelectOnFocusSpinCtrl).
            typed->Bind(wxEVT_SET_FOCUS, [typed](wxFocusEvent& event) {
                typed->SetSelection(-1, -1);
                event.Skip();
            });
            // Told as the text changes, by a key typed or by an arrow. wxEVT_SPINCTRL
            // comes for a typed number only as the focus leaves, which Enter and
            // Control+S do not wait for.
            typed->Bind(wxEVT_TEXT,
                        [edited, typed](wxCommandEvent&) { edited(typed->GetValue()); });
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

    void OnButton(DialogButton button) override {
        // Taken first, since a question may be asked before anything is sent, and
        // weakly, since a control can go while one is up.
        const wxWeakRef<wxWindow> focus(wxWindow::FindFocus());
        // An Apply is dropped while one is under way, whose own focus stays noted.
        if (g_shell->core.dialog_button(button)) {
            applied_from_ = focus;
        }
    }

    // What had the focus as the button was pressed that sent what is under way, until
    // Apply's answer; none once that window is gone.
    wxWeakRef<wxWindow> applied_from_;
    rust::Vec<DialogPage> pages_;
    // The place of each page's first control among all of them.
    std::vector<std::size_t> first_controls_;
    // Each control's widget, by its place among all the pages', once its page
    // is built. A check box of a list has none of its own.
    std::vector<wxWindow*> widgets_;
    // The shown text that explains each, in the same places, where it has one.
    std::vector<wxWindow*> explained_;
    std::vector<CheckList> check_lists_;
    std::vector<Named> named_;
    // The names of the audio devices, once the page that lists them is built.
    rust::Vec<rust::String> devices_;
    // The panel of the synthesizer's own settings once their page is built, and
    // each one's widget.
    wxPanel* own_ = nullptr;
    std::vector<wxWindow*> own_widgets_;
};

// Select Synthesizer: one list, whose state Rust holds as it does the settings
// dialog's controls. OK leaves it open until Core has answered. It is over
// `settings`, the settings dialog (open_select_dialog).
class SelectDialogWindow : public wxDialog {
public:
    SelectDialogWindow(PagesDialogWindow* settings, const SelectDialog& model)
        : wxDialog(settings, wxID_ANY, Text(model.title), wxDefaultPosition, wxDefaultSize,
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
        Fit();
        CentreOnScreen();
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

// The dialog in front, which is the one the user can be in: Select Synthesizer if it
// is open, or else the settings dialog; none where neither is.
wxDialog* FrontDialog() {
    if (g_shell == nullptr) {
        return nullptr;
    }
    if (g_shell->select != nullptr) {
        return g_shell->select;
    }
    return g_shell->settings;
}

// Brings back a minimized settings dialog, before the focus goes to it or to a window
// over it, whose close gives it the focus: Windows hides what is over a minimized one,
// and a reader has nothing to say of it.
void RestoreSettings() {
    if (g_shell != nullptr && g_shell->settings != nullptr && g_shell->settings->IsIconized()) {
        g_shell->settings->Iconize(false);
    }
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

        // The guardian ends Verbatim with the session, and quits it where
        // Restart Manager closes the guardian, so Windows' question is answered
        // yes and closes nothing, since the user may still cancel, and the end
        // does nothing and returns. So Core goes on where Restart Manager closes
        // Core alone, which the guardian is not told. Without these, wxApp's own handlers close every
        // window at the question and end the process at the end, on this thread,
        // with Core's other threads running.
        Bind(wxEVT_QUERY_END_SESSION, [](wxCloseEvent&) {});
        Bind(wxEVT_END_SESSION, [](wxCloseEvent&) {});

        // Before any window, as wxWidgets needs. Under a contrast
        // theme wxWidgets would still draw some controls in its dark colours,
        // where Windows' setting for applications is dark.
        if (!wxMSWImpl::IsHighContrast() &&
            SetAppearance(Appearance::System) != AppearanceResult::Ok) {
            dark_mode_refused();
        }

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

// Modal as a message box is, by an owner that is disabled, but with no loop of its
// own (wxDialog::ShowModal). It opens while a drain acts on what Core said, and a loop
// there would hold back the rest until it closed; and it closes at Core's word, which
// a message box's loop inside its own would hold back in turn. The menu's holds it back
// on purpose (GuiCore::take_told).
// wxWidgets has to know that the owner is disabled, or a message box over this window
// would enable it as the box closes (wxWindowDisabler).
void open_select_dialog(const SelectDialog& dialog) {
    if (g_shell == nullptr || g_shell->settings == nullptr || g_shell->select != nullptr) {
        return;
    }
    RestoreSettings();
    g_shell->select = new SelectDialogWindow(g_shell->settings, dialog);
    g_shell->settings->Disable();
    g_shell->select->Show(true);
}

void refresh_dialog() {
    if (g_shell != nullptr && g_shell->settings != nullptr) {
        g_shell->settings->Refresh();
    }
    if (g_shell != nullptr && g_shell->select != nullptr) {
        g_shell->select->Refresh();
    }
}

void rebuild_own_controls() {
    if (g_shell != nullptr && g_shell->settings != nullptr) {
        g_shell->settings->RebuildOwn();
    }
}

void focus_categories() {
    if (g_shell != nullptr && g_shell->settings != nullptr) {
        g_shell->settings->FocusCategories();
    }
}

void close_settings() {
    if (g_shell == nullptr || g_shell->settings == nullptr) {
        return;
    }
    wxDialog* const closed = std::exchange(g_shell->settings, nullptr);
    closed->Destroy();
    g_shell->core.settings_closed();
}

void close_select() {
    if (g_shell == nullptr || g_shell->select == nullptr) {
        return;
    }
    wxDialog* const closed = std::exchange(g_shell->select, nullptr);
    // First, since Windows activates one that is enabled as this one goes.
    g_shell->settings->Enable();
    closed->Destroy();
}

void show_failure(const FailureBox& failure) {
    if (g_shell == nullptr || g_shell->shutting_down) {
        return;
    }
    RestoreSettings();
    wxWindow* parent = FrontDialog();
    if (parent == nullptr) {
        parent = g_shell->frame;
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
    RestoreSettings();
    const bool yes =
        AskYesNo(g_shell->settings, wxString::FromUTF8(title.data(), title.size()),
                 wxString::FromUTF8(text.data(), text.size()), wxYES_DEFAULT | wxICON_WARNING);
    return yes && !g_shell->shutting_down;
}

std::size_t front_dialog_handle() {
    wxDialog* window = FrontDialog();
    return window == nullptr ? 0 : reinterpret_cast<std::size_t>(window->GetHWND());
}

void raise_front_dialog() {
    RestoreSettings();
    if (wxDialog* window = FrontDialog()) {
        window->Raise();
    }
}

void focus_front_dialog() {
    if (wxDialog* window = FrontDialog()) {
        window->SetFocus();
    }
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

void shut_down() {
    if (g_shell == nullptr) {
        return;
    }
    g_shell->shutting_down = true;
    SetWakeWindow(nullptr);
    EndNativeModalLoops();
    if (g_shell->tray != nullptr) {
        g_shell->tray->RemoveIcon();
    }
    // An owned window before its owner.
    for (wxDialog* dialog : {static_cast<wxDialog*>(g_shell->select),
                             static_cast<wxDialog*>(g_shell->settings)}) {
        if (dialog != nullptr) {
            dialog->Destroy();
        }
    }
    g_shell->settings = nullptr;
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

rust::Vec<BoxRead> read_check_box() {
    auto* check = new CheckBox(g_shell->frame, wxID_ANY, "Verbatim");
    check->SetAccessible(new CheckBoxAccessible(check, wxString()));
    rust::Vec<BoxRead> reads;
    const auto read = [&] {
        wxCOMPtr<IAccessible> object;
        VARIANT self = {};
        self.vt = VT_I4;
        self.lVal = CHILDID_SELF;
        VARIANT given = {};
        BoxRead now = {};
        now.is_drawn_by_wxwidgets = check->MSWIsOwnerDrawn();
        if (SUCCEEDED(::AccessibleObjectFromWindow(check->GetHWND(),
                                                   static_cast<DWORD>(OBJID_CLIENT),
                                                   IID_PPV_ARGS(&object)))) {
            object->get_accRole(self, &given);
            now.is_check_box = given.vt == VT_I4 && given.lVal == ROLE_SYSTEM_CHECKBUTTON;
            object->get_accState(self, &given);
            now.is_checked = given.vt == VT_I4 && (given.lVal & STATE_SYSTEM_CHECKED) != 0;
        }
        reads.push_back(now);
    };
    // A colour of its own has wxWidgets draw it, as dark mode does.
    check->SetForegroundColour(*wxRED);
    read();
    check->SetValue(true);
    read();
    check->SetForegroundColour(wxNullColour);
    read();
    check->Destroy();
    return reads;
}

} // namespace verbatim_gui
