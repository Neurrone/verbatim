//! MSAA's calls and `IAccessible2`'s.

use std::convert::Infallible;

use verbatim_ia2::Accessible;
use verbatim_model::WindowHandle;
use verbatim_recording::raw::Raw;
use verbatim_recording::utf16::Utf16;
use verbatim_windows_calls::api::msaa::{IntegerMessage, NavDir, Reached, TextField};
use verbatim_windows_calls::api::{Ia2Api, MsaaApi};
use windows::Win32::UI::Accessibility::{
    NAVDIR_FIRSTCHILD, NAVDIR_LASTCHILD, NAVDIR_NEXT, NAVDIR_PREVIOUS,
};

use crate::{Ia2, Live, Object, code};

pub(super) const fn message(message: IntegerMessage) -> verbatim_ia2::IntegerMessage {
    match message {
        IntegerMessage::TreeViewItemOfChild => verbatim_ia2::IntegerMessage::TreeViewItemOfChild,
        IntegerMessage::TreeViewNextItem => verbatim_ia2::IntegerMessage::TreeViewNextItem,
        IntegerMessage::TreeViewItemState => verbatim_ia2::IntegerMessage::TreeViewItemState,
        IntegerMessage::ListViewItemCount => verbatim_ia2::IntegerMessage::ListViewItemCount,
        IntegerMessage::LineFromChar => verbatim_ia2::IntegerMessage::LineFromChar,
        IntegerMessage::LineIndex => verbatim_ia2::IntegerMessage::LineIndex,
        IntegerMessage::LineLength => verbatim_ia2::IntegerMessage::LineLength,
        IntegerMessage::LineCount => verbatim_ia2::IntegerMessage::LineCount,
        IntegerMessage::TextLength => verbatim_ia2::IntegerMessage::TextLength,
    }
}

impl Ia2Api for Live {
    fn ia2_role(&mut self, object: &Ia2) -> Result<Result<i32, i32>, Infallible> {
        code(object.0.role())
    }

    fn ia2_states(&mut self, object: &Ia2) -> Result<Result<i32, i32>, Infallible> {
        code(object.0.states())
    }

    fn ia2_unique_id(&mut self, object: &Ia2) -> Result<Result<i32, i32>, Infallible> {
        code(object.0.unique_id())
    }

    fn ia2_group_position(
        &mut self,
        object: &Ia2,
    ) -> Result<Result<Option<(i32, i32, i32)>, i32>, Infallible> {
        let place = object.0.group_position();
        code(place.map(|place| place.map(|at| (at.level, at.similar, at.position))))
    }

    fn ia2_attributes(&mut self, object: &Ia2) -> Result<Result<String, i32>, Infallible> {
        code(object.0.attributes())
    }
}

impl MsaaApi for Live {
    fn object_from_event(
        &mut self,
        window: &WindowHandle,
        object: &i32,
        child: &i32,
    ) -> Result<Result<(Object, i32), i32>, Infallible> {
        let made = Accessible::of_event(isize::from(*window), *object, *child);
        code(made.map(|accessible| {
            let child = accessible.child();
            (Object(accessible), child)
        }))
    }

    fn with_child(&mut self, object: &Object, child: &i32) -> Result<Object, Infallible> {
        Ok(Object(object.0.with_child(*child)))
    }

    fn window_of(
        &mut self,
        object: &Object,
    ) -> Result<Result<Option<WindowHandle>, i32>, Infallible> {
        code(
            object
                .0
                .window_read()
                .map(|window| window.and_then(WindowHandle::new)),
        )
    }

    fn ia2_of(&mut self, object: &Object) -> Result<Result<Option<Ia2>, i32>, Infallible> {
        code(object.0.ia2().map(|ia2| ia2.map(Ia2)))
    }

    fn query_identity(&mut self, object: &Object) -> Result<Result<bool, i32>, Infallible> {
        code(object.0.has_identity())
    }

    fn identity_string(
        &mut self,
        object: &Object,
    ) -> Result<Result<Option<Vec<u8>>, i32>, Infallible> {
        code(object.0.identity_string())
    }

    fn address_of(
        &mut self,
        identity: &Vec<u8>,
    ) -> Result<Result<Option<(isize, i32, i32)>, i32>, Infallible> {
        code(verbatim_ia2::address_of(identity))
    }

    fn canonical(&mut self, object: &Object) -> Result<Option<usize>, Infallible> {
        Ok(object.0.canonical())
    }

    fn text_field(
        &mut self,
        object: &Object,
        read: &TextField,
    ) -> Result<Result<Option<Utf16>, i32>, Infallible> {
        let text = object.0.text_field(*read);
        code(text.map(|text| text.map(|text| Utf16::from(text.as_str()))))
    }

    fn role(&mut self, object: &Object) -> Result<Result<Raw, i32>, Infallible> {
        code(
            object
                .0
                .role_value()
                .map(|role| verbatim_uia::raw_variant(&role)),
        )
    }

    fn state(&mut self, object: &Object) -> Result<Result<Raw, i32>, Infallible> {
        code(
            object
                .0
                .state_value()
                .map(|state| verbatim_uia::raw_variant(&state)),
        )
    }

    fn location(
        &mut self,
        object: &Object,
    ) -> Result<Result<(i32, i32, i32, i32), i32>, Infallible> {
        let rect = object.0.location_read();
        code(rect.map(|rect| (rect.left, rect.top, rect.width, rect.height)))
    }

    fn parent(&mut self, object: &Object) -> Result<Result<Option<Object>, i32>, Infallible> {
        code(object.0.parent().map(|parent| parent.map(Object)))
    }

    fn children(
        &mut self,
        object: &Object,
        start: &i32,
        count: &usize,
    ) -> Result<Result<Vec<Reached<Object>>, i32>, Infallible> {
        let children = object.0.children_reached(*start, *count);
        code(children.map(|children| {
            children
                .into_iter()
                .map(|child| child.map(Object))
                .collect()
        }))
    }

    fn child_count(&mut self, object: &Object) -> Result<Result<i32, i32>, Infallible> {
        code(object.0.child_count())
    }

    fn focus(&mut self, object: &Object) -> Result<Result<Reached<Object>, i32>, Infallible> {
        code(object.0.focus_reached().map(|reached| reached.map(Object)))
    }

    fn selected_child(
        &mut self,
        object: &Object,
    ) -> Result<Result<Reached<Object>, i32>, Infallible> {
        code(
            object
                .0
                .selection_reached()
                .map(|reached| reached.map(Object)),
        )
    }

    fn navigate(
        &mut self,
        object: &Object,
        navdir: &NavDir,
    ) -> Result<Result<Reached<Object>, i32>, Infallible> {
        let navdir = match navdir {
            NavDir::Next => NAVDIR_NEXT,
            NavDir::Previous => NAVDIR_PREVIOUS,
            NavDir::FirstChild => NAVDIR_FIRSTCHILD,
            NavDir::LastChild => NAVDIR_LASTCHILD,
        };
        code(
            object
                .0
                .navigate_reached(navdir.cast_signed())
                .map(|reached| reached.map(Object)),
        )
    }

    fn take_focus(&mut self, object: &Object) -> Result<Result<(), i32>, Infallible> {
        code(object.0.take_focus())
    }

    fn send_message(
        &mut self,
        window: &WindowHandle,
        sent: &IntegerMessage,
        w: &usize,
        l: &isize,
    ) -> Result<Result<isize, i32>, Infallible> {
        let window = isize::from(*window);
        code(verbatim_ia2::send_integers(window, message(*sent), *w, *l))
    }

    fn edit_selection(
        &mut self,
        window: &WindowHandle,
    ) -> Result<Result<(u32, u32), i32>, Infallible> {
        code(verbatim_ia2::edit_selection(isize::from(*window)))
    }

    fn window_text(
        &mut self,
        window: &WindowHandle,
        length: &u32,
    ) -> Result<Result<Utf16, i32>, Infallible> {
        let text = verbatim_ia2::window_text(isize::from(*window), *length);
        code(text.map(Utf16::new))
    }

    fn edit_line(
        &mut self,
        window: &WindowHandle,
        line: &u32,
        length: &u16,
    ) -> Result<Result<Utf16, i32>, Infallible> {
        let text = verbatim_ia2::edit_line(isize::from(*window), *line, *length);
        code(text.map(Utf16::new))
    }
}
