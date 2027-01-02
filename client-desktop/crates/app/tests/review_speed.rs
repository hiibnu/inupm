//! Work and memory that must not grow without an end.

#[expect(dead_code, reason = "this file needs only a part of it")]
#[path = "common/mod.rs"]
mod common;

use std::sync::Arc;

use common::TestApp;
use gpui_kit::TestAppContext;
use inupm_domain::{ConversationId, NewFile};

const DESIGN: ConversationId = ConversationId(3);

/// A picture without compression, as a phone takes it but smaller.
fn photo(width: u32, height: u32) -> Vec<u8> {
    const HEAD: u32 = 54;
    let size = width * height * 4;
    let mut file = b"BM".to_vec();
    for value in [HEAD + size, 0, HEAD, 40, width, height] {
        file.extend(value.to_le_bytes());
    }
    // One layer of 32 bits per pixel.
    file.extend([1, 0, 32, 0]);
    for value in [0, size, 0, 0, 0, 0] {
        file.extend(value.to_le_bytes());
    }
    file.resize((HEAD + size) as usize, 200);
    file
}

/// Pictures that made room for each other while all were on screen used to load
/// again and again, so this never came to an end.
#[gpui_kit::test]
async fn many_large_photos_on_screen_are_loaded_once(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(DESIGN);
    let bytes: Arc<[u8]> = photo(2_600, 1_900).into();
    for part in 0..3 {
        app.workspace.update(app.cx, |data, cx| {
            let files = (0..8)
                .map(|ix| NewFile::from_bytes(format!("foto-{part}-{ix}.bmp"), Arc::clone(&bytes)));
            let files = data.name_files(files.collect());
            data.post_with(DESIGN, "Foto rak", files)
                .expect("a message");
            cx.notify();
        });
        app.settle();
    }
    let last = app.chat(DESIGN, |chat| {
        let files = &chat.messages.last().expect("a message").files;
        files.last().expect("a picture").id
    });

    // Large, it is loaded once more in its full size.
    app.click(("picture", last.0));
    app.settle();
    assert!(app.is_shown("file-viewer"));
    app.press("escape");
    app.settle();
    assert!(app.is_shown(("picture", last.0)));
}
