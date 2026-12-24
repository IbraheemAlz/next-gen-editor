//! Issue #219 - a command for a picture that is not there (any more) says so,
//! in the body as in every other place, and leaves no undo step.

use super::picture_command_tests::{every_place, send, the_picture, undo_depth};
use bridge::{Command, ErrorKind, Event, ImageWrapMode};

#[test]
fn a_command_for_a_picture_that_is_gone_is_refused_everywhere() {
    for (place, mut e) in every_place() {
        let im = the_picture(&mut e);
        /* The text behind it. */
        let (path, at, story) = (im.path, im.at + 3, im.story);
        let commands = [
            Command::ResizeImage {
                path: path.clone(),
                at,
                width_emu: 914_400,
                height_emu: 914_400,
                story: story.clone(),
            },
            Command::MoveImage {
                path: path.clone(),
                at,
                offset_h_emu: 0,
                offset_v_emu: 0,
                story: story.clone(),
            },
            Command::SetImageWrap {
                path,
                at,
                wrap: ImageWrapMode::Square,
                story,
                place: None,
            },
        ];
        let (steps, before) = (undo_depth(&e), e.undo.revision());
        for cmd in commands {
            let name = format!("{place}: {cmd:?}");
            match send(&mut e, cmd) {
                Event::Error { kind, .. } => assert_eq!(kind, Some(ErrorKind::NoSuchTarget)),
                other => panic!("{name}: {other:?}"),
            }
            assert_eq!(undo_depth(&e), steps, "{name}");
            assert_eq!(e.undo.revision(), before, "{name}");
        }
    }
}
