//! `App.layout` (L3b) on the real core over the fake network, offscreen and silent
//! (`harness = false`): the pane pool by slot, the models of the groups, tabs and dividers, the
//! counted signals, the effects on the source's panes, the composer's parked files, and the
//! C++ ownership of every pooled model. The script is `layout_models.qml`. A first part checks
//! the models' signals directly (a renamed chat is ONE `dataChanged` on its tab's model).

mod support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use cxx_qt_lib::{QByteArray, QGuiApplication, QQmlApplicationEngine, QUrl};
use kourier_app::{App, FixtureOptions, Launch, StartOptions};
use kourier_model::ConversationId;
use kourier_qt::bridge::qobject;
use kourier_qt::models;
use kourier_qt::{UiContext, UiOptions};
use kourier_viewmodel::layout::{
    At, GroupRow, How, Layout, Mins, Rect, TabFacts, TabKind, TabRow, view_of,
};

const SCRIPT: &str = include_str!("layout_models.qml");

static TAB_CHANGES: AtomicUsize = AtomicUsize::new(0);
static TAB_ROLES: AtomicUsize = AtomicUsize::new(0);
static GROUP_CHANGES: AtomicUsize = AtomicUsize::new(0);
static GROUP_BAD_ROLES: AtomicUsize = AtomicUsize::new(0);

const AREA: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 1000.0,
    h: 600.0,
};
const MINS: Mins = Mins {
    group_w: 100.0,
    group_h: 100.0,
};

fn facts(name2: &'static str) -> impl Fn(&[ConversationId]) -> Vec<Option<TabFacts>> {
    move |ids: &[ConversationId]| {
        ids.iter()
            .map(|id| {
                Some(TabFacts {
                    title: if id.0 == 2 { name2 } else { "Chat" }.to_owned(),
                    avatar_url: String::new(),
                    tint: "#112233".to_owned(),
                    unread: 0,
                })
            })
            .collect()
    }
}

fn three() -> Layout {
    let mut l = Layout::default();
    for (n, at) in [(1, At::Focused), (2, At::Beside), (3, At::Beside)] {
        l.open(TabKind::Chat(ConversationId(n)), How::Pinned, at);
    }
    l
}

/// A renamed chat is ONE `dataChanged` on its tab's model (the title role) and none on the other
/// groups' tab models; a new area changes only the geometry roles of the groups.
fn signals_of_the_rows() {
    let l = three();
    let a = view_of(&l, AREA, MINS, &facts("Two"));
    let b = view_of(&l, AREA, MINS, &facts("Zwei"));
    let mut tab_models: Vec<_> = a
        .groups
        .iter()
        .map(|_| qobject::new_tab_list_model())
        .collect();
    for (i, g) in a.groups.iter().enumerate() {
        let m = tab_models[i].pin_mut();
        assert!(models::set_rows(m, 1, a.tabs[&g.group].clone()));
    }
    let mut changed_per_model = Vec::new();
    for (i, g) in b.groups.iter().enumerate() {
        TAB_CHANGES.store(0, Ordering::SeqCst);
        TAB_ROLES.store(0, Ordering::SeqCst);
        let mut m = tab_models[i].pin_mut();
        let _conn = m.as_mut().on_data_changed(|_, _, _, roles| {
            TAB_CHANGES.fetch_add(1, Ordering::SeqCst);
            TAB_ROLES.fetch_add(roles.len() as usize, Ordering::SeqCst);
        });
        assert!(models::set_rows(m, 2, b.tabs[&g.group].clone()));
        changed_per_model.push((
            TAB_CHANGES.load(Ordering::SeqCst),
            TAB_ROLES.load(Ordering::SeqCst),
        ));
    }
    // Only chat 2's tab (the second group's) changed: one signal, one role (title).
    assert_eq!(changed_per_model, [(0, 0), (1, 1), (0, 0)]);

    // The one row of the narrow form (`allTabs`): every tab in reading order, a rename is ONE
    // `dataChanged` of one role (title), and a focus move changes `current` of two rows only.
    let mut all = qobject::new_tab_list_model();
    let mut am = all.pin_mut();
    assert!(models::set_rows(am.as_mut(), 1, a.all_tabs.clone()));
    TAB_CHANGES.store(0, Ordering::SeqCst);
    TAB_ROLES.store(0, Ordering::SeqCst);
    let _all_conn = am.as_mut().on_data_changed(|_, _, _, roles| {
        TAB_CHANGES.fetch_add(1, Ordering::SeqCst);
        TAB_ROLES.fetch_add(roles.len() as usize, Ordering::SeqCst);
    });
    assert!(models::set_rows(am.as_mut(), 2, b.all_tabs.clone()));
    assert_eq!(TAB_CHANGES.load(Ordering::SeqCst), 1);
    assert_eq!(TAB_ROLES.load(Ordering::SeqCst), 1);
    let mut moved = l.clone();
    let first = moved.reading_order()[0];
    moved.focus(first);
    let d = view_of(&moved, AREA, MINS, &facts("Zwei"));
    TAB_CHANGES.store(0, Ordering::SeqCst);
    assert!(models::set_rows(am, 3, d.all_tabs.clone()));
    assert_eq!(TAB_CHANGES.load(Ordering::SeqCst), 2);

    // A resize: only x, y, width and height (role ids 259..=262) of the groups.
    let mut l2 = l.clone();
    let div = kourier_viewmodel::layout::parse_divider_id(&a.dividers[0].id).expect("id");
    l2.resize(&div, 0.3);
    let c = view_of(&l2, AREA, MINS, &facts("Two"));
    let mut groups = qobject::new_group_list_model();
    let mut gm = groups.pin_mut();
    assert!(models::set_rows(gm.as_mut(), 1, a.groups.clone()));
    let _conn = gm.as_mut().on_data_changed(|_, _, _, roles| {
        GROUP_CHANGES.fetch_add(1, Ordering::SeqCst);
        let bad =
            (0..roles.len()).any(|i| !(259..=262).contains(&roles.get(i).copied().unwrap_or(0)));
        if bad {
            GROUP_BAD_ROLES.fetch_add(1, Ordering::SeqCst);
        }
    });
    assert!(models::set_rows(gm, 2, c.groups.clone()));
    assert!(
        GROUP_CHANGES.load(Ordering::SeqCst) >= 1,
        "the groups moved"
    );
    assert_eq!(
        GROUP_BAD_ROLES.load(Ordering::SeqCst),
        0,
        "geometry roles only"
    );
    let _ = GroupRow::changed_roles;
    let _ = TabRow::changed_roles;
}

fn main() {
    support::answer_list("layout_models");
    if std::env::var_os("QT_QPA_PLATFORM").is_none() {
        // SAFETY: single-threaded test binary, before the app and Qt start.
        unsafe { std::env::set_var("QT_QPA_PLATFORM", "offscreen") };
    }
    // SAFETY: as above.
    unsafe { std::env::set_var("QT_FORCE_STDERR_LOGGING", "1") };
    let dir = std::env::temp_dir().join(format!("kourier-layout-models-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a directory for the files");
    let file = dir.join("one.txt");
    std::fs::write(&file, "one").expect("write a file");
    let script = SCRIPT.replace("@F1@", &file.display().to_string());
    let app = App::start(StartOptions {
        launch: Launch::Fixture(FixtureOptions {
            link: true,
            qr_valid_for: Duration::from_millis(300),
            qr_codes: 3,
            messages_per_conversation: 40,
            ..FixtureOptions::default()
        }),
        ..StartOptions::default()
    })
    .expect("start the app");
    cxx_qt::init_crate!(kourier_qt);
    kourier_qt::set_context(UiContext { app: app.handle() });
    kourier_qt::set_options(UiOptions::default());
    let mut qt = QGuiApplication::new();
    signals_of_the_rows();
    println!("the rows' signals ... ok");
    let mut engine = QQmlApplicationEngine::new();
    if let Some(engine) = engine.as_mut() {
        engine.load_data(
            &QByteArray::from(script.as_str()),
            &QUrl::from("qrc:/kourier-tests/layout_models.qml"),
        );
    }
    let code = qt.as_mut().map_or(3, |qt| qt.exec());
    drop(engine);
    app.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
    if code == 0 {
        println!("App.layout on the real core ... ok\n\ntest result: ok. 1 passed; 0 failed");
    } else {
        println!(
            "App.layout on the real core ... FAILED (exit {code})\n\ntest result: FAILED. 0 passed; 1 failed"
        );
        std::process::exit(1);
    }
}
