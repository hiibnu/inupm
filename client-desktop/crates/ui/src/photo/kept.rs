//! The decoded photos: at most one per person and size, shared by everything
//! that shows them.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use gpui_kit::{App, EntityId, Global, RenderImage, Task, Window};
use inupm_domain::{MemberId, Picture};

use super::{SIDE, decode_kept};

/// The side for places up to the size of a message. Smaller ones shrink it, and
/// more than twice the size on screen would flicker.
const SMALL: u16 = 96;
/// Decoded photos take this much memory at most, except those on screen.
const MOST_MEMORY: usize = 24 * 1024 * 1024;
/// More faces than one frame draws.
const ON_SCREEN: u64 = 2_000;

/// What stands in the place of a photo.
pub enum Face {
    /// It will be there within a few frames.
    Coming,
    Photo(Arc<RenderImage>),
    /// Its file is damaged.
    Unreadable,
}

enum State {
    Coming {
        /// The views that show it, to be drawn again.
        views: HashSet<EntityId>,
        _decoding: Task<()>,
    },
    Ready(Arc<RenderImage>),
    Unreadable,
}

struct Entry {
    /// The photo it was made of. As long as it is here, no other one has its
    /// address.
    source: Arc<[u8]>,
    state: State,
    last_used: u64,
}

impl Entry {
    fn image(&self) -> Option<&Arc<RenderImage>> {
        match &self.state {
            State::Ready(image) => Some(image),
            State::Coming { .. } | State::Unreadable => None,
        }
    }

    fn weight(&self) -> usize {
        let bytes = self.image().and_then(|image| image.as_bytes(0));
        bytes.map_or(0, <[u8]>::len)
    }
}

type Key = (MemberId, u16);

#[derive(Default)]
struct Kept {
    entries: HashMap<Key, Entry>,
    /// Counts the times a face was asked for.
    clock: u64,
}

impl Global for Kept {}

impl Kept {
    /// Takes out what was unused for longest once there is too much.
    fn take_unused(&mut self, most: usize) -> Vec<Arc<RenderImage>> {
        let mut memory: usize = self.entries.values().map(Entry::weight).sum();
        let mut old = Vec::new();
        while memory > most {
            let entries = self.entries.iter();
            let entries = entries.filter(|(_, it)| it.image().is_some());
            let Some((key, _)) = entries
                .map(|(key, it)| (*key, it.last_used))
                .min_by_key(|(_, last_used)| *last_used)
                .filter(|(_, last_used)| last_used + ON_SCREEN < self.clock)
            else {
                break;
            };
            if let Some(entry) = self.entries.remove(&key) {
                memory -= entry.weight();
                old.extend(entry.image().cloned());
            }
        }
        old
    }
}

/// The photo of someone, decoded in the background the first time. The view
/// that is being drawn is drawn again once it is there.
pub(crate) fn face(
    member: MemberId,
    photo: &Picture,
    is_small: bool,
    window: &mut Window,
    cx: &mut App,
) -> Face {
    let key = (member, if is_small { SMALL } else { SIDE });
    let kept = cx.default_global::<Kept>();
    kept.clock += 1;
    let now = kept.clock;
    if let Some(entry) = kept.entries.get_mut(&key)
        && Arc::ptr_eq(&entry.source, &photo.bytes)
    {
        entry.last_used = now;
        return match &mut entry.state {
            State::Ready(image) => Face::Photo(image.clone()),
            State::Unreadable => Face::Unreadable,
            State::Coming { views, .. } => {
                views.insert(window.current_view());
                Face::Coming
            }
        };
    }
    let entry = Entry {
        source: photo.bytes.clone(),
        state: State::Coming {
            views: HashSet::from([window.current_view()]),
            _decoding: decode_later(key, photo, cx),
        },
        last_used: now,
    };
    let old = cx.default_global::<Kept>().entries.insert(key, entry);
    let old = old.and_then(|old| old.image().cloned());
    let_go(old.into_iter().collect(), window, cx);
    Face::Coming
}

/// Lets go of the photo of someone who has none any more.
pub(crate) fn forget(member: MemberId, window: &mut Window, cx: &mut App) {
    if !cx.has_global::<Kept>() || cx.global::<Kept>().entries.is_empty() {
        return;
    }
    let kept = cx.global_mut::<Kept>();
    let old = [SMALL, SIDE].map(|side| kept.entries.remove(&(member, side)));
    let old = old.iter().flatten().filter_map(Entry::image).cloned();
    let_go(old.collect(), window, cx);
}

/// What is being drawn may still show them.
fn let_go(images: Vec<Arc<RenderImage>>, window: &mut Window, cx: &mut App) {
    if !images.is_empty() {
        window.defer(cx, |window, cx| {
            for image in images {
                cx.drop_image(image, Some(window));
            }
        });
    }
}

fn decode_later(key: Key, photo: &Picture, cx: &App) -> Task<()> {
    let (photo, renderer) = (photo.clone(), cx.svg_renderer());
    let side = key.1;
    let decoding = cx
        .background_executor()
        .spawn(async move { decode_kept(&photo, side, &renderer) });
    cx.spawn(async move |cx| {
        let image = decoding.await;
        cx.update(|cx| {
            let kept = cx.default_global::<Kept>();
            let state = image.map_or(State::Unreadable, State::Ready);
            // A newer photo would have ended this task.
            let old = kept
                .entries
                .get_mut(&key)
                .map(|entry| std::mem::replace(&mut entry.state, state));
            let unused = kept.take_unused(MOST_MEMORY);
            for image in unused {
                cx.drop_image(image, None);
            }
            if let Some(State::Coming { views, .. }) = old {
                for view in views {
                    cx.notify(view);
                }
            }
        });
    })
}

#[cfg(test)]
mod tests {
    use gpui_kit::{
        Context, Image, ImageFormat, IntoElement, ParentElement, Render, Styled, SvgRenderer,
        TestAppContext, div,
    };
    use inupm_domain::{Member, Workspace, mock};

    use super::{super::encode, *};
    use crate::{PersonToken, TokenSize};

    /// Shows some faces, like any page.
    struct Faces {
        people: Vec<Member>,
        /// How often it was drawn.
        drawn: usize,
    }

    impl Render for Faces {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.drawn += 1;
            div()
                .size_full()
                .children(self.people.iter().flat_map(|it| {
                    let sizes = [TokenSize::Small, TokenSize::Large, TokenSize::Hero];
                    sizes.map(|size| PersonToken::new(it).size(size))
                }))
        }
    }

    fn photo(shade: u8) -> Picture {
        Picture::read(encode::jpeg(8, &[[shade; 3]; 64])).expect("a picture")
    }

    fn person(data: &mut Workspace, shade: Option<u8>) -> Member {
        match shade {
            Some(shade) => data.set_my_photo(photo(shade)),
            None => drop(data.remove_my_photo()),
        }
        data.member(data.me()).expect("me").clone()
    }

    #[gpui_kit::test]
    fn everything_shares_one_picture_per_person_and_size(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let mut data = mock::workspace();
        let me = person(&mut data, Some(90));
        let id = me.id;
        let other = data.members().iter().find(|it| it.id != id);
        let other = other.expect("someone else").clone();
        let (view, cx) = cx.add_window_view(|_, _| Faces {
            people: vec![me.clone(), me, other],
            drawn: 0,
        });
        let images = |cx: &mut gpui_kit::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|_, cx| {
                let kept = cx.default_global::<Kept>();
                let mut all: Vec<_> = kept.entries.iter().collect();
                all.sort_by_key(|(key, _)| key.1);
                let all = all.into_iter().map(|(key, it)| {
                    assert_eq!(key.0, id);
                    it.image().expect("decoded by now").id
                });
                all.collect::<Vec<_>>()
            })
        };
        // Six faces of the same person, and two pictures.
        let first = images(cx);
        assert_eq!(first.len(), 2);
        // Someone told the page that they are there, and then it rests.
        let drawn = view.read_with(cx, |it, _| it.drawn);
        assert!(drawn > 1);
        assert_eq!(images(cx), first);
        assert_eq!(view.read_with(cx, |it, _| it.drawn), drawn);

        let next = person(&mut data, Some(200));
        view.update(cx, |it, cx| {
            it.people = vec![next];
            cx.notify();
        });
        let second = images(cx);
        assert!(second.len() == 2 && second.iter().all(|it| !first.contains(it)));

        let bare = person(&mut data, None);
        view.update(cx, |it, cx| {
            it.people = vec![bare];
            cx.notify();
        });
        assert_eq!(images(cx).len(), 0);
    }

    #[gpui_kit::test]
    fn a_damaged_photo_gives_way_to_the_character(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let mut data = mock::workspace();
        let broken = Picture::read(b"\xff\xd8\xffnothing".to_vec()).expect("its first bytes");
        data.set_my_photo(broken);
        let me = data.member(data.me()).expect("me").clone();
        let (view, cx) = cx.add_window_view(|_, _| Faces {
            people: vec![me],
            drawn: 0,
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            let kept = cx.default_global::<Kept>();
            let mut states = kept.entries.values();
            assert!(states.all(|it| matches!(it.state, State::Unreadable)));
        });
        // It is not tried again and again.
        assert!(view.read_with(cx, |it, _| it.drawn) < 5);
    }

    #[gpui_kit::test]
    fn a_photo_with_far_too_many_pixels_is_not_decoded(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let mut data = mock::workspace();
        // It weighs little, but decoded it would take hundreds of times more
        // memory than a photo that was made here.
        let side = 2048;
        let huge = encode::jpeg(side, &vec![[90; 3]; usize::from(side).pow(2)]);
        data.set_my_photo(Picture::read(huge).expect("few bytes"));
        let me = data.member(data.me()).expect("me").clone();
        let (_, cx) = cx.add_window_view(|_, _| Faces {
            people: vec![me],
            drawn: 0,
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            let kept = cx.default_global::<Kept>();
            let mut states = kept.entries.values();
            assert!(states.all(|it| matches!(it.state, State::Unreadable)));
        });
    }

    #[gpui_kit::test]
    fn many_changes_leave_one_picture_per_size(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let mut data = mock::workspace();
        let me = person(&mut data, Some(0));
        let (view, cx) = cx.add_window_view(|_, _| Faces {
            people: vec![me],
            drawn: 0,
        });
        for shade in 1..=100 {
            let next = person(&mut data, Some(shade));
            view.update(cx, |it, cx| {
                it.people = vec![next];
                cx.notify();
            });
            // Every other one changes again before it was decoded.
            if shade % 2 == 0 {
                cx.run_until_parked();
            } else {
                cx.update(|window, cx| window.draw(cx).clear(cx));
            }
        }
        cx.update(|_, cx| {
            let kept = cx.default_global::<Kept>();
            assert_eq!(kept.entries.len(), 2);
            let mut entries = kept.entries.values();
            assert!(entries.all(|it| {
                let image = it.image().and_then(|image| image.as_bytes(0));
                image.is_some_and(|it| it[0].abs_diff(100) <= 4)
            }));
        });
    }

    fn entry(last_used: u64) -> Entry {
        let file = b"P6\n8 8\n255\n".iter().copied().chain([90; 192]);
        let image = Image::from_bytes(ImageFormat::Pnm, file.collect());
        let image = image.to_image_data(SvgRenderer::new(Arc::new(())));
        Entry {
            source: Arc::from([0_u8]),
            state: State::Ready(image.expect("a picture")),
            last_used,
        }
    }

    #[test]
    fn only_photos_that_nobody_sees_make_room() {
        let mut kept = Kept {
            clock: ON_SCREEN + 10,
            ..Kept::default()
        };
        for (id, last_used) in [(1, 5), (2, 3), (3, ON_SCREEN)] {
            kept.entries.insert((MemberId(id), SMALL), entry(last_used));
        }
        // Each takes 256 bytes.
        assert_eq!(kept.take_unused(768).len(), 0);
        assert_eq!(kept.take_unused(512).len(), 1);
        assert!(!kept.entries.contains_key(&(MemberId(2), SMALL)));
        // The last one was drawn a moment ago.
        assert_eq!(kept.take_unused(0).len(), 1);
        assert_eq!(kept.entries.len(), 1);
    }
}
