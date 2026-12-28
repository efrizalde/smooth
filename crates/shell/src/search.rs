//! What typing in Start finds.
use crate::state::*;
use crate::ui::g;
use smooth_core::bookmarks::Bookmark;
use smooth_core::command::{self, Shell};
use smooth_core::edit::TextBox;
use smooth_core::i18n::tr;
use smooth_core::removal::Remove;
use smooth_core::{calc, query, quickadd, search};
use smooth_platform::stats::Program;
use smooth_platform::util::file_stem;

/// Pages of Windows settings people look for, with words they might type.
const PAGES: &[(&str, &str, char)] = &[
    ("Display", "ms-settings:display", g::SCREEN),
    ("Sound", "ms-settings:sound", g::SPEAKER),
    ("Bluetooth and devices", "ms-settings:bluetooth", g::BLUETOOTH),
    ("Wi-Fi", "ms-settings:network-wifi", g::WIFI[4]),
    ("Network and internet", "ms-settings:network", g::NETWORK),
    ("Wallpaper", "ms-settings:personalization-background", g::PICTURE),
    ("Colours", "ms-settings:personalization-colors", g::BRUSH),
    ("Installed apps", "ms-settings:appsfeatures", g::APPS),
    ("Default apps", "ms-settings:defaultapps", g::APPS),
    ("Startup apps", "ms-settings:startupapps", g::APPS),
    ("Windows Update", "ms-settings:windowsupdate", g::RESTART),
    ("Power and sleep", "ms-settings:powersleep", g::POWER),
    ("Storage", "ms-settings:storagesense", g::DISK),
    ("Mouse", "ms-settings:mousetouchpad", g::SETTINGS),
    ("Keyboard", "ms-settings:easeofaccess-keyboard", g::KEYBOARD),
    ("Language and region", "ms-settings:regionlanguage", g::GLOBE),
    ("Date and time", "ms-settings:dateandtime", g::CLOCK),
    ("Printers and scanners", "ms-settings:printers", g::FILE),
    ("Accounts", "ms-settings:yourinfo", g::PERSON),
    ("Privacy and security", "ms-settings:privacy", g::SHIELD),
    ("Windows Security", "windowsdefender:", g::SHIELD),
    ("Night light", "ms-settings:nightlight", g::NIGHT),
    ("Taskbar", "ms-settings:taskbar", g::APPS),
    ("About this PC", "ms-settings:about", g::INFO),
];

fn hit(title: &str, sub: &str, icon: IconRef, kind: &'static str, act: Act, score: i32) -> Hit {
    Hit { title: title.into(), sub: sub.into(), icon, act, kind, more: vec![], score }
}

pub fn app_hit(st: &State, id: &str, score: i32) -> Hit {
    let key = st.cfg.bar.icons.get(id).cloned().unwrap_or(id.into());
    let game = id.starts_with("steam:");
    let mut h = hit(&st.app_name(id), "", IconRef::App(key), if game { tr("Game") } else { tr("App") }, Act::Launch(id.into()), score);
    h.more = with_app(st, id).concat();
    h
}
/// Where the program of an app is.
pub fn place(st: &State, id: &str) -> Option<(char, &'static str, Act)> {
    let a = st.app(id);
    let act = match a {
        // A pinned program goes by its path.
        None if id.contains(":\\") => Act::Reveal(id.into()),
        Some(a) if a.target.contains(":\\") => Act::Reveal(a.target.clone()),
        Some(a) if !a.place.is_empty() => Act::Url(a.place.clone()),
        _ => return None,
    };
    Some((g::FOLDER, tr("Open file location"), act))
}
/// What else can be done with an app: to run it, to have it at hand, to be rid of it.
pub fn with_app(st: &State, id: &str) -> [Vec<(char, &'static str, Act)>; 3] {
    let mut run = vec![];
    if !id.starts_with("steam:") {
        run.push((g::SHIELD, tr("Run as administrator"), Act::Admin(id.into())));
    }
    run.extend(place(st, id));
    if let Some((family, _)) = id.split_once('!') {
        run.push((g::SETTINGS, tr("App settings"), Act::Url(format!("ms-settings:appsfeatures-app?{family}"))));
    }
    let mut v = vec![];
    let start = crate::views::start::pinned(st).iter().any(|p| p == id);
    v.push(if start { (g::UNPIN, tr("Unpin from Start"), Act::StartPin(id.into(), false)) } else { (g::PIN, tr("Pin to Start"), Act::StartPin(id.into(), true)) });
    let bar = st.pins().iter().any(|p| p == id);
    v.push(if bar { (g::UNPIN, tr("Unpin from the bar"), Act::Unpin(id.into())) } else { (g::PIN, tr("Pin to the bar"), Act::Pin(id.into())) });
    let gone = match st.app(id).map_or(&Remove::No, |a| &a.remove) {
        Remove::No => vec![],
        // Steam asks by itself, and the list of Windows has a button of its own.
        Remove::Steam(_) => vec![(g::DELETE, tr("Uninstall…"), Act::Uninstall(id.into()))],
        Remove::List => vec![(g::DELETE, tr("Uninstall…"), Act::Url("ms-settings:appsfeatures".into()))],
        Remove::Package(_) | Remove::Entry(_) => vec![(g::DELETE, tr("Uninstall…"), Act::Open(What::Menu(Menu::Uninstall(id.into()))))],
    };
    [run, v, gone]
}
/// After something was pinned or unpinned, with the results still on the screen.
pub fn pins_changed(st: &mut State) {
    let more: Vec<_> = st.results.iter().map(|h| if let Act::Launch(id) = &h.act { Some(with_app(st, id).concat()) } else { None }).collect();
    for (h, more) in st.results.iter_mut().zip(more) {
        h.more = more.unwrap_or(std::mem::take(&mut h.more));
    }
}
/// What a result is remembered by. None for the web, sums and timers, which are made of what was typed, and for windows,
/// which close. What ends the session has none either: a habit should not bring it closer to a hasty Enter.
fn key(h: &Hit) -> Option<String> {
    match (&h.act, &h.icon) {
        (Act::Launch(id), _) => Some(id.clone()),
        (Act::Url(path), IconRef::File(_)) => Some(path.clone()),
        (Act::Url(u), _) if h.sub == smooth_core::APP || h.sub == tr("Windows settings") => Some(u.clone()),
        (Act::Open(w), _) if h.sub == smooth_core::APP => Some(format!("{w:?}")),
        (Act::Focus, _) => Some("Focus".into()),
        (Act::ColorPicker, _) => Some("ColorPicker".into()),
        _ => None,
    }
}
/// Count what is being opened. Says whether there is something new to save.
pub fn learn(st: &mut State, h: &Hit) -> bool {
    let Some(k) = key(h).filter(|_| st.cfg.search.learn) else { return false };
    st.habits.used(&k, st.now);
    true
}
/// Both here and in `learn` the time is `st.now`: local and up to a minute old, which is nothing against weeks.
fn habit(st: &State, h: &Hit) -> i32 {
    if st.habits.is_empty() || !st.cfg.search.learn {
        return 0;
    }
    key(h).map_or(0, |k| st.habits.boost(&k, st.now))
}
pub fn file_hit(st: &State, f: &smooth_platform::files::Hit) -> Hit {
    let dir = std::path::Path::new(&f.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let mut h = hit(&f.name, &dir, IconRef::File(f.path.clone()), if f.folder { tr("Folder") } else { tr("File") }, Act::Url(f.path.clone()), 60);
    h.more = vec![(g::FOLDER, tr("Show in folder"), Act::Reveal(f.path.clone())), (g::COPY, tr("Copy the path"), Act::Copy(f.path.clone()))];
    h.score += habit(st, &h);
    h
}
/// A command, in every shell there is. Nothing runs before one of them is chosen.
fn commands(st: &State, command: &str) -> Vec<Hit> {
    // A sign on its own is a command that is still being typed.
    let shells = Shell::ALL.into_iter().filter(|_| !command.is_empty());
    // The list of apps is at hand; looking for the file would be work with every key.
    let there = |s: &Shell| *s != Shell::Terminal || st.apps.iter().any(|a| a.id.starts_with("Microsoft.WindowsTerminal"));
    let run = |s: Shell| {
        let act = |admin| Act::Run(s, command.into(), admin);
        let mut h = hit(command, &tr("Run in {}").replace("{}", s.name()), IconRef::Glyph(g::CODE), tr("Command"), act(false), 1000);
        h.more = vec![(g::SHIELD, tr("Run as administrator"), act(true)), (g::COPY, tr("Copy"), Act::Copy(command.into()))];
        h
    };
    shells.filter(there).map(run).collect()
}
/// What a result is, for those who hear the list. Of a command that is the shell; the rest is the same in every line.
pub fn spoken(h: &Hit) -> &str {
    if matches!(h.act, Act::Run(..)) {
        &h.sub
    } else {
        h.kind
    }
}
/// What Ctrl+Enter does with a result.
pub fn as_admin(h: &Hit) -> Option<Act> {
    h.more.iter().map(|m| &m.2).find(|a| matches!(a, Act::Admin(_) | Act::Run(_, _, true))).cloned()
}

/// The best few of what browsers keep, so that everything else keeps its place.
fn bookmarks(st: &State, q: &str) -> Vec<Hit> {
    const MAX: usize = 4;
    if q.chars().count() < 2 {
        return vec![];
    }
    let mut v: Vec<(i32, &Bookmark)> = vec![];
    for b in &st.bookmarks {
        // Among thousands of titles there are always some with the right letters in between others, which is worth 200 at most.
        let good = |s: &i32| *s > 200;
        let title = search::score(q, &b.title).filter(good).map(|s| s - 40);
        let host = search::score(q, b.host()).filter(good).map(|s| s - 200);
        v.extend(title.max(host).map(|s| (s, b)));
    }
    v.sort_by_key(|(s, b)| (-s, b.title.len()));
    v.truncate(MAX);
    let hit =
        |(s, b): (i32, &Bookmark)| Hit { more: vec![(g::COPY, tr("Copy"), Act::Copy(b.url.clone()))], ..hit(&b.title, &b.url, IconRef::Glyph(g::GLOBE), tr("Bookmark"), Act::Url(b.url.clone()), s) };
    v.into_iter().map(hit).collect()
}

/// What a running program is called: like the app, if it is one.
pub fn program_name(st: &State, p: &Program) -> String {
    st.app_name(st.apps.iter().find(|a| a.target.eq_ignore_ascii_case(&p.exe)).map_or(&p.exe, |a| &a.id))
}
/// The running programs of that name. Choosing one only asks.
fn to_end(st: &State, name: &str) -> Vec<Hit> {
    // Less than this is not the beginning of a word: "kill time" does not mean RuntimeBroker.
    let vague = 400 * name.split_whitespace().count() as i32;
    let found = st.programs.iter().filter_map(|p| {
        let title = program_name(st, p);
        let s = search::score(name, &title).max(search::score(name, &file_stem(&p.exe))).filter(|s| *s > vague)?;
        let sub = if p.ids.len() > 1 { format!("{} · {}", p.exe, p.ids.len()) } else { p.exe.clone() };
        Some(hit(&title, &sub, IconRef::App(p.exe.clone()), tr("Process"), Act::Open(What::Menu(Menu::End(p.clone()))), 900 + (s / 10).min(99)))
    });
    let mut v: Vec<Hit> = found.collect();
    sort(&mut v);
    v.truncate(5);
    v
}

/// Everything that can be answered at once. Files arrive later, from `file_hit`, and what `kill` can end from `State::programs`.
pub fn results(st: &State, query: &str) -> Vec<Hit> {
    let q = query.trim();
    if q.is_empty() {
        return vec![];
    }
    if let Some(c) = command::typed(q) {
        // The field takes no more than this, so the end may be missing, and half a command may do anything.
        let whole = query.chars().count() < TextBox::MOST;
        return if whole { commands(st, c) } else { vec![] };
    }
    let e = st.cfg.search.engine;
    let web = hit(q, &tr("Search with {}").replace("{}", e.name()), IconRef::Glyph(g::GLOBE), tr("Web"), Act::Url(e.url(q)), 40);
    let asked = query::parse(q, st.today());
    // Only files have a size or an extension, so nothing else can be meant.
    if st.cfg.search.files && asked.filters() {
        return vec![web];
    }
    let named = asked.words.as_str();
    let mut v = vec![web];
    if let Some(x) = calc::eval(q, smooth_platform::util::decimal_comma()) {
        let s = calc::show(x);
        v.push(hit(&s, q, IconRef::Glyph(g::CALC), tr("Result"), Act::Copy(s.replace(' ', "")), 1000));
    }
    if let Some(name) = search::end(q) {
        v.extend(to_end(st, name));
    }
    let words: Vec<&str> = q.split_whitespace().collect();
    if let Some(s) = quickadd::timer(q) {
        v.push(hit(&format!("{} {}", tr("Timer"), smooth_core::i18n::exact(s)), "", IconRef::Glyph(g::TIMER), tr("Command"), Act::Timer(s), 990));
    }
    if let Some((name, url)) = search::shortcut(q) {
        v.push(hit(&format!("{}: {}", name, words[1..].join(" ")), "", IconRef::Glyph(g::GLOBE), tr("Web"), Act::Url(url), 950));
    }
    for a in &st.apps {
        if let Some(s) = search::score(named, &a.name) {
            // Something already open or pinned is more likely to be meant.
            let known = st.tasks.iter().any(|t| t.id == a.id) as i32 * 25;
            v.push(app_hit(st, &a.id, s + known));
        }
    }
    let commands: [(&'static str, char, Act); 13] = [
        ("Settings", g::SETTINGS, Act::Open(What::Settings(Page::General))),
        ("Lock", g::LOCK, Act::Session(Session::Lock)),
        ("Sleep", g::MOON, Act::Session(Session::Sleep)),
        ("Restart", g::RESTART, Act::Session(Session::Restart)),
        ("Shut down", g::POWER, Act::Session(Session::ShutDown)),
        ("Sign out", g::SIGN_OUT, Act::Session(Session::SignOut)),
        ("Focus", g::FOCUS, Act::Focus),
        ("Quick settings", g::SETTINGS, Act::Open(What::Quick(Quick::Main))),
        ("Screenshot", g::PICTURE, Act::Url("ms-screenclip:".into())),
        ("Clipboard", g::STASH, Act::Open(What::Clips)),
        ("Colour picker", g::PICKER, Act::ColorPicker),
        ("Task Manager", g::SPEED, Act::Url("taskmgr.exe".into())),
        ("Weather", g::SUN, Act::Open(What::Weather)),
    ];
    for (name, glyph, act) in commands {
        if name == "Weather" && st.weather.is_none() {
            continue;
        }
        if let Some(s) = search::score(named, tr(name)).max(search::score(named, name)) {
            v.push(hit(tr(name), smooth_core::APP, IconRef::Glyph(glyph), tr("Command"), act, s - 30));
        }
    }
    for (name, url, glyph) in PAGES {
        if let Some(s) = search::score(named, tr(name)).max(search::score(named, name)) {
            v.push(hit(tr(name), tr("Windows settings"), IconRef::Glyph(*glyph), tr("Settings"), Act::Url(url.to_string()), s - 45));
        }
    }
    for w in &st.wins {
        if named.chars().count() >= 3 {
            if let Some(s) = search::score(named, &w.title).filter(|s| *s > 100) {
                let id = st.owner.get(&w.hwnd).cloned().unwrap_or_default();
                v.push(hit(&w.title, &st.app_name(&id), IconRef::App(id), tr("Open window"), Act::Window(w.hwnd), s - 70));
            }
        }
    }
    v.extend(bookmarks(st, named));
    if let Some(u) = search::as_url(q) {
        v.push(hit(q, tr("Open in the browser"), IconRef::Glyph(g::GLOBE), tr("Web"), Act::Url(u), 940));
    }
    v.iter_mut().for_each(|h| h.score += habit(st, h));
    sort(&mut v);
    v
}
pub fn sort(v: &mut [Hit]) {
    v.sort_by(|a, b| b.score.cmp(&a.score).then(a.title.len().cmp(&b.title.len())));
}
/// Recompute search results after the app list changed, keeping file hits that arrived earlier, with the score they came with.
pub fn refresh(st: &State, query: &str, previous: &[Hit]) -> Vec<Hit> {
    let mut v = results(st, query);
    if !v.is_empty() && command::typed(query).is_none() {
        v.extend(previous.iter().filter(|h| matches!(h.icon, IconRef::File(_))).cloned());
        sort(&mut v);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    fn state() -> State {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.apps = ["Notepad", "Notion", "Steam", "Calculator"].iter().map(|n| smooth_platform::apps::App { id: n.to_lowercase(), name: n.to_string(), ..Default::default() }).collect();
        st
    }
    #[test]
    fn the_obvious_answer_comes_first() {
        let st = state();
        let first = |q: &str| results(&st, q)[0].title.clone();
        assert_eq!(first("notep"), "Notepad");
        assert_eq!(first("2+2*3"), "8");
        assert_eq!(first("timer 10"), "Timer 10m");
        assert_eq!(first("таймер 10"), "Timer 10m");
        assert_eq!(first("таймер 1ч 30м"), "Timer 1h 30m");
        assert_eq!(first("yt lofi beats"), "YouTube: lofi beats");
        assert_eq!(first("rust-lang.org"), "rust-lang.org");
        assert_eq!(first("shut"), "Shut down");
        assert_eq!(first("how tall is the eiffel tower"), "how tall is the eiffel tower");
        assert!(results(&st, "  ").is_empty());
    }
    #[test]
    fn a_command_can_only_be_run() {
        let mut st = state();
        let shells = |v: &[Hit]| {
            let one = |h: &Hit| match &h.act {
                Act::Run(s, c, false) if c == "echo  2+2 > a.txt" && h.title == *c => *s,
                _ => panic!("{} is not the command", h.title),
            };
            v.iter().map(one).collect::<Vec<_>>()
        };
        let q = " > echo  2+2 > a.txt ";
        assert_eq!(shells(&results(&st, q)), [Shell::PowerShell, Shell::Cmd]);
        // The apps are known a moment later. Files found for what was typed before have nothing to do with it.
        st.apps.push(smooth_platform::apps::App { id: "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".into(), name: "Terminal".into(), ..Default::default() });
        let file = file_hit(&st, &smooth_platform::files::Hit { name: "echo.txt".into(), path: r"C:\echo.txt".into(), folder: false });
        let v = refresh(&st, q, &[file]);
        assert_eq!(shells(&v), Shell::ALL);
        assert_eq!((v[1].sub.as_str(), spoken(&v[1]), spoken(&results(&st, "notep")[0])), ("Run in Command Prompt", "Run in Command Prompt", "App"));
        // What was too long for the field has lost its end.
        let mut field = TextBox::default();
        field.insert(&format!("> echo {}", "x".repeat(3000)));
        assert!(results(&st, &field.text).is_empty());
        assert_eq!(results(&st, &field.text[..TextBox::MOST - 1]).len(), 3);
        // A sign alone is no command, and nothing to search the web for.
        assert!(results(&st, ">").is_empty() && refresh(&st, " > ", &v).is_empty());
        assert!(!results(&st, "a > b").iter().any(|h| matches!(h.act, Act::Run(..))));
    }
    #[test]
    fn only_apps_and_commands_run_as_administrator() {
        let st = state();
        assert!(matches!(as_admin(&results(&st, "notep")[0]), Some(Act::Admin(id)) if id == "notepad"));
        assert!(matches!(as_admin(&results(&st, "> dir")[1]), Some(Act::Run(Shell::Cmd, c, true)) if c == "dir"));
        assert!(as_admin(&results(&st, "2+2")[0]).is_none());
    }
    #[test]
    fn pinning_from_the_results_can_be_taken_back() {
        let mut st = state();
        st.results = results(&st, "notep");
        let can = |st: &State, on: bool| st.results[0].more.iter().any(|m| matches!(&m.2, Act::StartPin(id, x) if id == "notepad" && *x == on));
        assert!(can(&st, true) && !can(&st, false));
        st.cfg.bar.start_pins = Some(vec!["notepad".into()]);
        pins_changed(&mut st);
        assert!(can(&st, false) && !can(&st, true));
        assert!(st.results.iter().filter(|h| !matches!(h.act, Act::Launch(_))).all(|h| h.more.is_empty()));
    }
    #[test]
    fn an_app_can_be_found_and_removed() {
        let mut st = state();
        let what = |st: &State, id: &str| with_app(st, id).concat().iter().map(|m| m.1).collect::<Vec<_>>();
        let (at, off) = ("Open file location", "Uninstall…");
        assert!(![at, off].iter().any(|t| what(&st, "notepad").contains(t)));
        (st.apps[0].target, st.apps[0].remove) = (r"C:\Notes\n.exe".into(), Remove::Entry(Default::default()));
        assert!([at, off].iter().all(|t| what(&st, "notepad").contains(t)));
        // Nothing goes without a question.
        assert!(with_app(&st, "notepad")[2].iter().all(|m| matches!(&m.2, Act::Open(What::Menu(Menu::Uninstall(id))) if id == "notepad")));
        (st.apps[1].id, st.apps[1].place) = ("Notion_x!App".into(), r"C:\Apps\Notion".into());
        assert!([at, "App settings"].iter().all(|t| what(&st, "Notion_x!App").contains(t)));
        assert!(what(&st, r"D:\tool.exe").contains(&at));
    }
    #[test]
    fn a_program_ends_only_after_a_question() {
        let mut st = state();
        let p = |exe: &str, n: u32| Program { exe: exe.into(), ids: (0..n).map(|i| (8 + i, 1)).collect() };
        st.programs = vec![p(r"C:\B\Browser.exe", 12), p(r"C:\N\n.exe", 1), p(r"C:\Ź\Źródło.exe", 1), p(r"C:\W\RuntimeBroker.exe", 2)];
        st.apps[0].target = r"c:\n\N.EXE".into();
        st.apps.push(smooth_platform::apps::App { id: "b".into(), name: "Skills Browser".into(), ..Default::default() });
        for (q, title, sub) in [
            ("kill browser", "Browser", r"C:\B\Browser.exe · 12"),
            // An app goes by its name, and by that of its file.
            ("KILL notepad", "Notepad", r"C:\N\n.exe"),
            ("kill n.exe", "Notepad", r"C:\N\n.exe"),
            ("kill zrodlo", "Źródło", r"C:\Ź\Źródło.exe"),
        ] {
            let v = results(&st, q);
            assert_eq!((v[0].title.as_str(), v[0].sub.as_str()), (title, sub), "{q}");
            assert!(matches!(&v[0].act, Act::Open(What::Menu(Menu::End(p))) if st.programs.contains(p)));
            assert!(v.iter().any(|h| matches!(h.act, Act::Url(_))), "the web is still there");
        }
        let any = |st: &State, q: &str| results(st, q).iter().any(|h| matches!(h.act, Act::Open(What::Menu(Menu::End(_)))));
        assert!(results(&st, "kill browser").iter().all(|h| !matches!(h.act, Act::EndProgram(_))));
        assert!(["browser", "kill", "kill bill", "kill time", "kill bwsr", "skill browser"].iter().all(|q| !any(&st, q)));
        assert_eq!(results(&st, "kill bill")[0].title, "kill bill");
        st.programs = (0..30).map(|i| p(&format!(r"C:\{i}\tool.exe"), 1)).collect();
        assert_eq!(results(&st, "kill tool").len(), 6);
        st.programs.clear();
        assert!(!any(&st, "kill browser"));
    }
    /// Reads the sources, so that no text of the interface is forgotten.
    #[test]
    fn everything_has_a_translation() {
        fn walk(dir: &std::path::Path, out: &mut Vec<String>) {
            for f in std::fs::read_dir(dir).unwrap().flatten() {
                if f.path().is_dir() {
                    walk(&f.path(), out);
                } else if f.path().extension().is_some_and(|e| e == "rs") {
                    let s = std::fs::read_to_string(f.path()).unwrap();
                    out.extend(s.split("tr(\"").skip(1).filter_map(|t| Some(t[..t.find("\")")?].to_string())));
                }
            }
        }
        let mut all: Vec<String> = PAGES.iter().map(|p| p.0.to_string()).collect();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
        all.retain(|t| !t.contains("\").skip"));
        assert!(all.len() > 300);
        let missing: Vec<_> = all.iter().filter(|t| !smooth_core::i18n::known(t)).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }
    #[test]
    fn the_web_is_always_an_option() {
        assert!(results(&state(), "zzzz").iter().any(|h| matches!(&h.act, Act::Url(u) if u.contains("zzzz"))));
    }
    fn add(st: &mut State, names: &[&str]) {
        st.apps.extend(names.iter().map(|n| smooth_platform::apps::App { id: n.to_lowercase(), name: n.to_string(), ..Default::default() }));
    }
    /// Look for something and open the result with this name, as often as it says.
    fn open(st: &mut State, q: &str, title: &str, times: usize) {
        let h = results(st, q).into_iter().find(|h| h.title == title).unwrap();
        (0..times).for_each(|_| assert!(learn(st, &h), "{title}"));
    }
    fn titles(st: &State, q: &str) -> Vec<String> {
        results(st, q).into_iter().map(|h| h.title).collect()
    }
    #[test]
    fn what_was_opened_comes_first_among_similar_ones() {
        let mut st = state();
        assert_eq!(titles(&st, "not")[..2], ["Notion", "Notepad"]);
        open(&mut st, "notep", "Notepad", 1);
        assert_eq!(titles(&st, "not")[..2], ["Notepad", "Notion"]);
        open(&mut st, "notion", "Notion", 3);
        assert_eq!(titles(&st, "not")[..2], ["Notion", "Notepad"]);
        // Months later it is as if nothing had happened.
        open(&mut st, "notep", "Notepad", 9);
        st.now += 400 * 86400;
        assert_eq!(titles(&st, "not")[..2], ["Notion", "Notepad"]);
    }
    #[test]
    fn a_habit_never_beats_a_better_match() {
        let mut st = state();
        add(&mut st, &["Steam Support Center", "Terminal Studio", "Sort Team Emails At Midnight", "Outlook", "Look"]);
        for (q, title) in [("steam", "Steam Support Center"), ("steam", "Sort Team Emails At Midnight"), ("look", "Outlook"), ("stu", "Terminal Studio")] {
            open(&mut st, q, title, 1000);
        }
        // Being open counts too.
        st.tasks = vec![smooth_core::tasks::Task { id: "steam support center".into(), windows: vec![1], pinned: false }];
        assert_eq!(titles(&st, "steam")[..3], ["Steam", "Steam Support Center", "Sort Team Emails At Midnight"]);
        assert_eq!(titles(&st, "look")[..2], ["Look", "Outlook"]);
        add(&mut st, &["Stuff"]);
        assert_eq!(titles(&st, "stu")[..2], ["Stuff", "Terminal Studio"]);
        assert_eq!(titles(&st, "2+2")[0], "4");
    }
    #[test]
    fn without_learning_nothing_is_counted_and_nothing_moves() {
        let mut st = state();
        open(&mut st, "notep", "Notepad", 5);
        st.cfg.search.learn = false;
        assert_eq!(titles(&st, "not")[..2], ["Notion", "Notepad"]);
        let (h, before) = (results(&st, "notion").remove(0), st.habits.clone());
        assert!(!learn(&mut st, &h) && st.habits == before);
        assert_eq!(file_hit(&st, &file("a.txt")).score, 60);
        // What was learned is still there afterwards.
        st.cfg.search.learn = true;
        assert_eq!(titles(&st, "not")[0], "Notepad");
    }
    #[test]
    fn what_was_typed_is_never_remembered() {
        let mut st = state();
        st.wins = vec![smooth_platform::wins::Win { hwnd: 1, title: "Harbour plans".into(), aumid: String::new(), exe: String::new(), pid: 1, minimized: false, monitor: 1 }];
        for (q, kind) in [("yt lofi", "Web"), ("rust-lang.org", "Web"), ("harbour", "Web"), ("harbour", "Open window"), ("2+2*3", "Result"), ("timer 10", "Command"), ("shut", "Command")] {
            let h = results(&st, q).into_iter().find(|h| h.kind == kind).unwrap();
            assert_eq!(key(&h), None, "{q}: {}", h.title);
            assert!(!learn(&mut st, &h) && st.habits.is_empty());
        }
        for (q, k) in [
            ("notep", "notepad"),
            ("wallpaper", "ms-settings:personalization-background"),
            ("windows security", "windowsdefender:"),
            ("screenshot", "ms-screenclip:"),
            ("clipboard", "Clips"),
            ("focus", "Focus"),
            ("colour picker", "ColorPicker"),
        ] {
            assert_eq!(key(&results(&st, q)[0]).as_deref(), Some(k));
        }
        assert_eq!(key(&file_hit(&st, &file("a.txt"))).as_deref(), Some(r"C:\a.txt"));
        // Neither a command nor what `kill` ends: one is typed, the other should not come closer to Enter.
        st.programs = vec![Program { exe: r"C:\B\Browser.exe".into(), ids: vec![(8, 1)] }];
        for q in ["> dir", "kill browser"] {
            assert_eq!(key(&results(&st, q)[0]), None, "{q}");
        }
    }
    fn file(name: &str) -> smooth_platform::files::Hit {
        smooth_platform::files::Hit { name: name.into(), path: format!(r"C:\{name}"), folder: false }
    }
    #[test]
    fn a_habit_counts_once_for_a_file() {
        let mut st = state();
        let h = file_hit(&st, &file("notes.txt"));
        (0..3).for_each(|_| assert!(learn(&mut st, &h)));
        assert_eq!((h.score, file_hit(&st, &file("notes.txt")).score, file_hit(&st, &file("nothing.txt")).score), (60, 90, 60));
        let mut v = results(&st, "notep");
        v.push(file_hit(&st, &file("notes.txt")));
        for _ in 0..3 {
            v = refresh(&st, "notep", &v);
            assert_eq!(v.iter().filter(|h| h.title == "notes.txt").map(|h| h.score).collect::<Vec<_>>(), [90]);
        }
        assert_eq!(v[0].title, "Notepad");
    }
    #[test]
    fn a_search_with_a_filter_is_about_files() {
        let mut st = state();
        let titles = |st: &State, q: &str| results(st, q).into_iter().map(|h| h.title).collect::<Vec<_>>();
        for q in ["ext:pdf", "note ext:pdf", "timer 10 size:>1mb", "yt dm:week"] {
            assert_eq!(titles(&st, q), [q]);
        }
        // Not finished yet: the words find what they find without it.
        assert!(titles(&st, "notep ext:").contains(&"Notepad".into()));
        assert_eq!(titles(&st, "size:"), ["size:"]);
        let file = file_hit(&st, &smooth_platform::files::Hit { name: "a.pdf".into(), path: r"C:\a.pdf".into(), folder: false });
        assert_eq!(refresh(&st, "ext:pdf", &[file])[0].title, "a.pdf");
        st.cfg.search.files = false;
        assert!(titles(&st, "notep ext:pdf").contains(&"Notepad".into()));
    }
    fn marked(pages: &[(&str, &str)]) -> State {
        State { bookmarks: pages.iter().filter_map(|(t, u)| Bookmark::new(t, u)).collect(), ..state() }
    }
    fn found(st: &State, q: &str) -> Vec<String> {
        results(st, q).into_iter().filter(|h| h.kind == "Bookmark").map(|h| h.title).collect()
    }
    #[test]
    fn bookmarks_are_found_below_an_app_of_the_same_name() {
        let st = marked(&[("Notion", "https://www.notion.so/"), ("Zażółć", "https://a.example/x"), ("Release notes", "https://github.com/x")]);
        let v = results(&st, "notion");
        assert!(matches!((&v[0].act, &v[1].act), (Act::Launch(id), Act::Url(u)) if id == "notion" && u == "https://www.notion.so/"));
        assert!(matches!(&v[1].more[..], [(_, _, Act::Copy(u))] if u == "https://www.notion.so/"));
        assert_eq!(found(&st, "zazolc"), ["Zażółć"]);
        assert_eq!(found(&st, "github"), ["Release notes"], "by its site");
        assert_eq!(found(&st, "n"), [""; 0], "one letter says too little");
        assert!(search::score("relsnotes", "Release notes").is_some() && found(&st, "relsnotes").is_empty(), "so do letters in between others");
        assert_eq!(found(&state(), "notion"), [""; 0]);
    }
    #[test]
    fn only_the_best_bookmarks_are_shown() {
        let mut st = marked(&[("A page about rust", "https://a.example/"), ("b", "https://rust.example/"), ("Rust book", "https://c.example/")]);
        assert_eq!(found(&st, "rust"), ["Rust book", "b", "A page about rust"]);
        st.bookmarks.extend((0..50).filter_map(|n| Bookmark::new(&format!("Rust {n}"), &format!("https://d.example/{n}"))));
        assert_eq!(found(&st, "rust").len(), 4);
        assert!(results(&st, "rust").iter().any(|h| h.kind == "Web"));
    }
    /// `cargo test --release -p smooth-shell -- --ignored --nocapture many_bookmarks`
    #[test]
    #[ignore = "measures"]
    fn many_bookmarks_do_not_slow_down_typing() {
        let words = ["Guide", "release", "notes", "Rust", "weather", "Zażółć", "how", "to", "build", "documentation", "News", "GitHub"];
        let title = |n: usize| (0..7).map(|k| words[(n * 7 + k * k * 5 + n / 12) % words.len()]).collect::<Vec<_>>().join(" ");
        let mut st = state();
        for on in [false, true] {
            if on {
                st.bookmarks = (0..10_000).filter_map(|n| Bookmark::new(&title(n), &format!("https://www.site{}.example/some/page/{n}", n % 900))).collect();
            }
            for q in ["ru", "github", "rust release", "qqqq", "site12", "how to build documentation"] {
                let mut took = [(); 41].map(|_| {
                    let t = std::time::Instant::now();
                    drop(results(&st, q));
                    t.elapsed()
                });
                took.sort();
                println!("{} bookmarks, {q}: {:?}, at best {:?}", st.bookmarks.len(), took[20], took[0]);
            }
        }
    }
    #[test]
    fn refresh_drops_uninstalled_apps_and_keeps_files() {
        let mut st = state();
        let mut prev = results(&st, "notep");
        prev.push(file_hit(&st, &smooth_platform::files::Hit { name: "notes.txt".into(), path: r"C:\notes.txt".into(), folder: false }));
        st.apps.retain(|a| a.id != "notepad");
        let after = refresh(&st, "notep", &prev);
        assert!(!after.iter().any(|h| matches!(&h.act, Act::Launch(id) if id == "notepad")));
        assert!(after.iter().any(|h| matches!(&h.icon, IconRef::File(p) if p == r"C:\notes.txt")));
    }
}
