//! A photo for the profile: from a file to the faces, and back.

#[expect(dead_code, reason = "this file needs only a part of it")]
#[path = "common/mod.rs"]
mod common;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicUsize, Ordering},
};

use common::TestApp;
use gpui_kit::{
    ExternalPaths, FileDropEvent, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PlatformInput, Role, TestAppContext,
    component::WindowExt,
    point, px,
    test::{ElementSnapshot, TestQueryExt, TestWindowExt},
};
use inupm_domain::{Picture, PictureFormat, Workspace, mock};
use inupm_settings::Section;

const INVITED: &str = "sekar@studiokemasan.example";

/// A file that goes with its test.
struct File(PathBuf);

impl File {
    fn new(name: &str, bytes: &[u8]) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("inupm-photo-{}-{number}-{name}", process::id());
        let path = env::temp_dir().join(name);
        fs::write(&path, bytes).expect("written");
        Self(path)
    }

    /// A picture with stripes, 90 wide and 60 high, so that every place in it
    /// looks different. An uncompressed PNG needs no encoder.
    fn picture() -> Self {
        let mut rows = Vec::new();
        for y in 0..60_u8 {
            rows.push(0);
            rows.extend((0..90_u8).flat_map(|x| [x * 2, y * 4, 200 - x]));
        }
        let mut packed = vec![0x78, 0x01, 1];
        let length = u16::try_from(rows.len()).expect("one block is enough");
        packed.extend(length.to_le_bytes());
        packed.extend((!length).to_le_bytes());
        packed.extend(&rows);
        let (mut low, mut high) = (1_u32, 0_u32);
        for byte in &rows {
            low = (low + u32::from(*byte)) % 65_521;
            high = (high + low) % 65_521;
        }
        packed.extend((high << 16 | low).to_be_bytes());

        let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
        let head = [0, 0, 0, 90, 0, 0, 0, 60, 8, 2, 0, 0, 0];
        for (kind, content) in [(b"IHDR", &head[..]), (b"IDAT", &packed), (b"IEND", &[])] {
            let length = u32::try_from(content.len()).expect("a small file");
            file.extend(length.to_be_bytes());
            let start = file.len();
            file.extend(kind);
            file.extend(content);
            let sum = file[start..].iter().fold(u32::MAX, |sum, byte| {
                (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
                    sum >> 1 ^ (0xEDB8_8320 * (sum & 1))
                })
            });
            file.extend((!sum).to_be_bytes());
        }
        Self::new("foto.png", &file)
    }
}

impl Drop for File {
    fn drop(&mut self) {
        // An error means that it is gone already.
        _ = fs::remove_file(&self.0);
    }
}

/// A folder that goes with its test.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        Self(env::temp_dir().join(format!("inupm-photo-data-{}", process::id())))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // An error means the test never wrote anything.
        _ = fs::remove_dir_all(&self.0);
    }
}

fn mine(data: &Workspace) -> Option<Picture> {
    data.member(data.me()).and_then(|me| me.photo.clone())
}

impl<'a> TestApp<'a> {
    /// The application as someone opens it.
    async fn launch(cx: &'a mut TestAppContext, folder: &Path) -> Self {
        cx.update(inupm::init);
        let opening = cx.update(|cx| inupm::launch(Some(folder), false, cx));
        let (window, shell) = opening.await.expect("open the test window");
        let workspace = shell.read_with(cx, |shell, _| shell.workspace().clone());
        Self {
            window,
            shell,
            workspace,
            cx,
        }
    }

    async fn profile(cx: &'a mut TestAppContext) -> Self {
        let mut app = Self::open(cx).await;
        let shell = app.shell.clone();
        app.step(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.open_settings(Some(Section::Profile), window, cx);
            });
        });
        app.settle();
        app
    }

    fn choose(&mut self, file: &File) {
        self.click("change-photo");
        let path = file.0.clone();
        self.cx.simulate_path_prompt_response(move |options| {
            assert!(options.files && !options.multiple);
            Some(vec![path])
        });
        self.settle();
    }

    fn label(&mut self, id: &'static str, role: Role) -> String {
        self.step(|window, _| {
            let it = window.find(id);
            assert_eq!(it.role(), Some(role));
            it.label().expect("a name").to_owned()
        })
    }

    fn is_asked(&mut self) -> bool {
        self.step(WindowExt::has_active_dialog)
    }

    fn photo(&mut self) -> Option<Picture> {
        self.data(mine)
    }

    /// Whether a surface says that what is held above it can be dropped there.
    fn is_drop_offered(&mut self) -> bool {
        self.step(|window, _| {
            window
                .find_all("drop-hint")
                .iter()
                .any(ElementSnapshot::visible)
        })
    }

    fn drop_on_photo(&mut self, file: &File) {
        // Whoever used the keyboard last has not moved the pointer since.
        self.press("shift-tab");
        let path = file.0.clone();
        self.step(|window, cx| {
            let position = window.find("profile-photo").bounds().center();
            let paths = ExternalPaths([path].into_iter().collect());
            for event in [
                FileDropEvent::Entered { position, paths },
                FileDropEvent::Pending { position },
            ] {
                window.dispatch_event(PlatformInput::FileDrop(event), cx);
            }
        });
        assert!(self.is_drop_offered());
        self.step(|window, cx| {
            let position = window.find("profile-photo").bounds().center();
            let event = FileDropEvent::Submit { position };
            window.dispatch_event(PlatformInput::FileDrop(event), cx);
        });
        assert!(!self.is_drop_offered());
        self.settle();
    }

    fn drag_stage(&mut self, right: f32) {
        self.step(|window, cx| {
            let center = window.find("photo-stage").bounds().center();
            let modifiers = Modifiers::default();
            let down = MouseDownEvent {
                button: MouseButton::Left,
                position: center,
                modifiers,
                click_count: 1,
                first_mouse: false,
            };
            window.dispatch_event(PlatformInput::MouseDown(down), cx);
        });
        self.step(|window, cx| {
            // Far outside of the square, which still holds it.
            let position = window.find("photo-stage").bounds().center() + point(px(right), px(0.));
            let drag = MouseMoveEvent {
                position,
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            };
            window.dispatch_event(PlatformInput::MouseMove(drag), cx);
        });
        self.step(|window, cx| {
            let position = window.find("photo-stage").bounds().center() + point(px(right), px(0.));
            let up = MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
            };
            window.dispatch_event(PlatformInput::MouseUp(up), cx);
        });
    }
}

#[gpui_kit::test]
async fn a_photo_is_chosen_removed_and_brought_back(cx: &mut TestAppContext) {
    let file = File::picture();
    let mut app = TestApp::profile(cx).await;
    assert!(!app.is_shown("remove-photo"));
    app.choose(&file);
    assert!(app.is_asked() && app.photo().is_none());
    // The keyboard is on the picture, and Enter uses it.
    app.press("enter");
    app.settle();
    assert!(!app.is_asked());
    let photo = app.photo().expect("a photo");
    assert_eq!(photo.format, PictureFormat::Jpeg);
    let original = fs::read(&file.0).expect("the file");
    assert!(
        !photo
            .bytes
            .windows(40)
            .any(|it| original.windows(40).any(|of| of == it))
    );

    app.click("remove-photo");
    assert!(app.photo().is_none() && !app.is_shown("remove-photo"));
    app.click("undo-remove-photo");
    assert_eq!(app.photo(), Some(photo));
}

#[gpui_kit::test]
async fn cancelling_changes_nothing(cx: &mut TestAppContext) {
    let file = File::picture();
    let mut app = TestApp::profile(cx).await;
    app.choose(&file);
    app.press("escape");
    app.settle();
    assert!(!app.is_asked() && app.photo().is_none());
    app.choose(&file);
    app.click("cancel-photo");
    assert!(!app.is_asked() && app.photo().is_none());
    // Nor does closing the window of the system.
    app.click("change-photo");
    app.cx.simulate_path_prompt_response(|_| None);
    app.settle();
    assert!(!app.is_asked() && !app.is_shown("photo-note"));
}

#[gpui_kit::test]
async fn the_picture_is_placed_by_hand_and_by_keys(cx: &mut TestAppContext) {
    let file = File::picture();
    let mut app = TestApp::profile(cx).await;
    let mut place = |act: &dyn Fn(&mut TestApp)| {
        app.choose(&file);
        act(&mut app);
        app.click("use-photo");
        app.photo().expect("a photo")
    };
    let middle = place(&|_| {});
    let left = place(&|app| app.drag_stage(2_000.));
    assert_ne!(left, middle);
    // As far as it goes, whether pulled or pushed there.
    let same = place(&|app| {
        for _ in 0..10 {
            app.press("shift-right");
        }
    });
    assert_eq!(same, left);
    // There is nothing above or below until it is larger.
    assert_eq!(place(&|app| app.press("up")), middle);
    let large = place(&|app| app.press("+"));
    assert_ne!(large, middle);
    assert_ne!(
        place(&|app| {
            app.press("+");
            app.press("up");
        }),
        large
    );
    let back = |app: &mut TestApp| {
        app.press("=");
        app.press("-");
    };
    assert_eq!(place(&back), middle);
    // The next stop is the slider, where the arrows change the size and plus
    // does too.
    let slider = |app: &mut TestApp| {
        app.press("tab");
        app.press("right");
        app.press("-");
        app.press("+");
    };
    assert_eq!(place(&slider), large);
}

#[gpui_kit::test]
async fn a_screen_reader_knows_the_photo_and_its_dialog(cx: &mut TestAppContext) {
    let file = File::picture();
    let mut app = TestApp::profile(cx).await;
    let bare = app.label("profile-photo", Role::Image);
    app.choose(&file);
    app.label("photo-stage", Role::Image);
    let slider = app.step(|window, _| {
        let all = window.find_all_by_role(Role::Slider);
        let [slider] = all.as_slice() else {
            panic!("one slider instead of {}", all.len());
        };
        slider.label().map(str::to_owned)
    });
    assert!(slider.is_some_and(|it| !it.is_empty()));
    app.click("use-photo");
    assert_ne!(app.label("profile-photo", Role::Image), bare);
}

#[gpui_kit::test]
async fn a_file_that_makes_no_photo_says_so_once(cx: &mut TestAppContext) {
    let (good, bad) = (File::picture(), File::new("foto.jpg", b"GIF89a"));
    let mut app = TestApp::profile(cx).await;
    app.choose(&bad);
    assert!(!app.is_asked() && app.is_shown("photo-note"));
    app.choose(&good);
    assert!(app.is_asked() && !app.is_shown("photo-note"));
}

#[gpui_kit::test]
async fn a_picture_can_be_dropped_on_the_photo(cx: &mut TestAppContext) {
    let file = File::picture();
    let mut app = TestApp::profile(cx).await;
    app.drop_on_photo(&file);
    assert!(app.is_asked());
    app.press("enter");
    app.settle();
    assert!(app.photo().is_some());
}

#[gpui_kit::test]
async fn only_the_last_way_to_a_picture_counts(cx: &mut TestAppContext) {
    let file = File::picture();
    let mut app = TestApp::profile(cx).await;
    // The window of the system does not keep anyone from dropping a picture.
    app.click("change-photo");
    app.drop_on_photo(&file);
    assert!(app.is_asked());
    let path = file.0.clone();
    app.cx.simulate_path_prompt_response(|_| Some(vec![path]));
    app.settle();
    app.press("escape");
    app.settle();
    assert!(!app.is_asked() && app.photo().is_none());
}

#[gpui_kit::test]
async fn a_newer_photo_takes_the_undo_of_the_old_one_away(cx: &mut TestAppContext) {
    let file = File::picture();
    let mut app = TestApp::profile(cx).await;
    app.choose(&file);
    app.press("enter");
    app.settle();
    app.click("remove-photo");
    assert!(app.is_shown("undo-remove-photo"));
    app.choose(&file);
    app.press("+");
    app.press("enter");
    app.settle();
    assert!(app.photo().is_some() && !app.is_shown("undo-remove-photo"));
}

#[gpui_kit::test]
async fn a_photo_never_reaches_another_workspace_or_account(cx: &mut TestAppContext) {
    let file = File::picture();
    let mut app = TestApp::profile(cx).await;
    let shell = app.shell.clone();
    let path = file.0.clone();
    // The window of the system stays open while someone switches.
    app.click("change-photo");
    let here = app.data(Workspace::id);
    let all = app.data(Workspace::workspaces);
    let other = all.iter().find(|it| it.id != here).expect("another").id;
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| shell.switch_workspace(other, window, cx));
    });
    app.settle();
    app.cx.simulate_path_prompt_response(|_| Some(vec![path]));
    app.settle();
    assert!(!app.is_asked() && app.photo().is_none());

    // The same with the dialog open, while someone signs out.
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_settings(Some(Section::Profile), window, cx);
        });
    });
    app.settle();
    app.choose(&file);
    app.click("use-photo");
    assert!(app.photo().is_some());
    app.choose(&file);
    app.step(|window, cx| shell.update(cx, |shell, cx| shell.sign_out(window, cx)));
    app.settle();
    assert!(!app.is_asked());
    app.click("try-new");
    app.input("123456");
    app.settle();
    assert!(app.is_shown("your-profile") && !app.is_shown("remove-photo"));
}

#[gpui_kit::test]
async fn someone_new_can_join_with_a_photo(cx: &mut TestAppContext) {
    let file = File::picture();
    let mut app = TestApp::open(cx).await;
    let shell = app.shell.clone();
    app.step(|window, cx| shell.update(cx, |shell, cx| shell.sign_out(window, cx)));
    app.settle();
    app.click("try-invited");
    app.input("123456");
    app.settle();
    assert!(app.is_shown("your-profile"));
    app.input("Sekar");
    app.choose(&file);
    app.press("enter");
    app.settle();
    assert!(!app.is_asked() && app.is_shown("remove-photo"));
    app.click("remove-photo");
    assert!(!app.is_shown("remove-photo"));
    app.choose(&file);
    app.press("enter");
    app.settle();
    // Going back and forward again forgets nothing.
    app.press("escape");
    app.settle();
    assert!(!app.is_shown("your-profile"));
    app.press("enter");
    app.settle();
    assert!(app.is_shown("remove-photo"));
    app.click("finish-profile");
    assert!(app.data(Workspace::is_signed_in));
    let photo = app.photo().expect("a photo");

    // Whoever invited them sees it too.
    let known = app.data(|data| {
        let mut home = data.clone();
        home.sign_out();
        assert!(mock::sign_in(&mut home, mock::ACCOUNT));
        let first = home.workspaces()[0].id;
        home.switch_workspace(first);
        let all = home.members().to_vec();
        all.into_iter().find(|it| *it.contact.email == *INVITED)
    });
    assert_eq!(known.and_then(|it| it.photo), Some(photo));
}

#[gpui_kit::test]
async fn a_photo_is_there_after_a_restart(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let (file, folder) = (File::picture(), Folder::new());
    let photo = {
        let mut app = TestApp::launch(cx, &folder.0).await;
        app.click("try-new");
        app.input("123456");
        app.settle();
        app.input("Sari Dewi");
        app.choose(&file);
        app.press("enter");
        app.settle();
        app.click("finish-profile");
        app.settle();
        app.input("Toko Melati");
        app.press("enter");
        app.settle();
        app.click("step-on");
        app.press("tab");
        app.input("Pembukaan toko");
        app.press("enter");
        app.settle();
        let photo = app.photo().expect("a photo");
        app.cx.quit();
        photo
    };
    let mut app = TestApp::launch(later, &folder.0).await;
    app.settle();
    assert_eq!(app.photo(), Some(photo));
}
