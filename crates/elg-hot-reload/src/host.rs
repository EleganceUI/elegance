//! The view of an app that is built again while it runs: it shows the views of a module, shows how
//! the last build and load went, and loads the module again when it is a new file.
//!
//! The module is shown as items of a `ForEach` keyed by the number of the load, so that a load that
//! succeeds unmounts what the one before made, and its state goes with it; what the host keeps
//! stays. A build or a load that fails leaves the views that were there, and says why.

use crate::runner::Build;
use crate::watch::{Change, WatchOptions, Watcher};
use crate::{LoadError, Loader, Module};
use elg_geometry::Alignment;
use elg_paint::{Color, ShapeStyle};
use elg_reactive::{State, Timer, after, every};
use elg_ui::{
    Button, DecorationExt, ForEach, HStack, If, IntoView, Prop, Text, VStack, View, ViewExt, ZStack,
};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the host shows of the module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HotReloadShow {
    /// The root view of the module, which is the app.
    #[default]
    Root,
    /// A list of the previews of the module, and the one that is picked.
    Previews,
}

/// What the host is given to do its work.
#[derive(Debug, Clone)]
pub struct HotReloadOptions {
    /// The file of the module, which is built by the build command.
    pub module: PathBuf,
    /// The command that builds the module, run in a shell. None: the module is only loaded again
    /// when its file changes.
    pub build_command: Option<String>,
    /// The files and folders whose change starts a build.
    pub watch: Vec<PathBuf>,
    pub show: HotReloadShow,
    /// The hash of the layout of the types that the app shares with its module, 0 for none.
    pub app_hash: u64,
}

impl HotReloadOptions {
    pub fn new(module: impl Into<PathBuf>) -> Self {
        Self {
            module: module.into(),
            build_command: None,
            watch: Vec::new(),
            show: HotReloadShow::Root,
            app_hash: 0,
        }
    }
}

/// How the last build or load went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotReloadStatus {
    /// There is no module yet.
    Waiting,
    Building,
    /// The build or the load failed: the first line of what it said.
    Failed(String),
    /// A module was loaded, in this many milliseconds.
    Reloaded(u64),
    /// Nothing is going on, and what is shown is what was loaded last.
    Idle,
}

/// A view of a module: what a load gives to show.
#[derive(Clone, Default)]
pub struct ModuleViews {
    pub root: Option<Rc<dyn Fn() -> View>>,
    pub previews: Vec<PreviewViews>,
}

#[derive(Clone)]
pub struct PreviewViews {
    pub name: String,
    pub make: Rc<dyn Fn() -> View>,
}

impl ModuleViews {
    /// The views of a module that was loaded from a file.
    pub fn of(module: &Module) -> Self {
        let root = module.has_root().then(|| {
            let module = module.clone();

            Rc::new(move || module.root().unwrap_or_else(View::empty)) as Rc<dyn Fn() -> View>
        });
        let previews = module
            .previews()
            .iter()
            .map(|preview| {
                let preview = preview.clone();

                PreviewViews {
                    name: preview.name.clone(),
                    make: Rc::new(move || preview.view()),
                }
            })
            .collect();

        Self { root, previews }
    }
}

/// How a module is loaded: from the file, with the hash of the layout the app shares. The text of
/// the error is what the badge says.
pub type LoadFn = Box<dyn FnMut(&Path, u64) -> Result<ModuleViews, String>>;

/// The load of modules from files, which is what an app uses.
pub fn load_from_files() -> LoadFn {
    let mut loader = Loader::new();

    Box::new(move |path, app_hash| match loader.load(path, app_hash) {
        Ok(module) => Ok(ModuleViews::of(&module)),
        Err(error) => Err(describe(&error)),
    })
}

fn describe(error: &LoadError) -> String {
    error.to_string()
}

/// How long "Reloaded" stays in the badge, in seconds.
const BADGE_SECONDS: f64 = 2.5;

struct Inner {
    options: HotReloadOptions,
    load: RefCell<LoadFn>,
    views: RefCell<Option<ModuleViews>>,
    status: State<HotReloadStatus>,
    /// The numbers of the loads that are shown: the last one.
    loads: State<Vec<u64>>,
    output: State<Vec<String>>,
    show_output: State<bool>,
    selected: State<usize>,
    build: RefCell<Option<Build>>,
    /// What the watcher found, for the timer to take.
    found: Arc<Mutex<Vec<Change>>>,
    badge_timer: RefCell<Option<Timer>>,
    count: std::cell::Cell<u64>,
}

/// The host of a module. Keep it as long as the module is shown: it stops watching and ends a build
/// that is running when the last copy of it is dropped.
#[derive(Clone)]
pub struct HotReload {
    inner: Rc<Inner>,
    _watcher: Rc<Option<Watcher>>,
    _timer: Rc<Timer>,
}

impl HotReload {
    /// A host that loads modules from files, and watches the files and the module.
    pub fn new(options: HotReloadOptions) -> Self {
        Self::with(options, load_from_files(), true)
    }

    /// A host that loads modules as `load` says, and does not watch files unless `watch` is true: the
    /// changes are then given with [`found`](Self::found).
    pub fn with(options: HotReloadOptions, load: LoadFn, watch: bool) -> Self {
        let found = Arc::new(Mutex::new(Vec::new()));
        let watcher = watch.then(|| {
            let noted = found.clone();
            let mut watching = WatchOptions::new(&options.module, options.watch.clone());

            watching.poll = Duration::from_millis(250);

            Watcher::start(watching, move |change| {
                noted.lock().unwrap_or_else(|e| e.into_inner()).push(change);
            })
        });

        let inner = Rc::new(Inner {
            options,
            load: RefCell::new(load),
            views: RefCell::new(None),
            status: State::new(HotReloadStatus::Waiting),
            loads: State::new(Vec::new()),
            output: State::new(Vec::new()),
            show_output: State::new(true),
            selected: State::new(0),
            build: RefCell::new(None),
            found,
            badge_timer: RefCell::new(None),
            count: std::cell::Cell::new(0),
        });

        // What is there already is loaded now, and not when it changes.
        if inner.options.module.exists() {
            inner.load_module();
        }

        // The timer does not keep the host: the host that is dropped ends a build that is running.
        let ticking = Rc::downgrade(&inner);
        let timer = every(0.1, move || {
            if let Some(inner) = ticking.upgrade() {
                inner.tick();
            }
        });

        Self {
            inner,
            _watcher: Rc::new(watcher),
            _timer: Rc::new(timer),
        }
    }

    pub fn status(&self) -> HotReloadStatus {
        self.inner.status.get()
    }

    /// The lines of the output of the last build that failed.
    pub fn output(&self) -> Vec<String> {
        self.inner.output.get()
    }

    /// Picks the preview at `index` of the list, as a press on its name does.
    pub fn pick_preview(&self, index: usize) {
        self.inner.selected.set(index);
    }

    /// Says that `change` was found, as the watcher does: it is acted on at the next tick.
    pub fn found(&self, change: Change) {
        self.inner
            .found
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(change);
    }

    /// Does what a timer does: takes what the watcher found, and looks at the build.
    pub fn tick(&self) {
        self.inner.tick();
    }

    /// The view: what the module shows, and over it the badge and, after a build that failed, what it
    /// said.
    pub fn view(&self) -> View {
        // The view keeps the host: the watcher and the timer go on while the view is shown, even
        // when what the app made the view of is let go of.
        let keep = self.clone();
        let content = ForEach::new(
            self.inner.loads,
            |load| *load,
            move |_| keep.inner.shown_view(),
        );
        let badge = badge(&self.inner);
        let panel = panel(&self.inner);

        ZStack::new()
            .alignment(Alignment::TOP_TRAILING)
            .child(content)
            .child(
                VStack::new()
                    .spacing(4.0)
                    .child(badge)
                    .child(panel)
                    .padding(8.0),
            )
            .into_view()
    }
}

impl Inner {
    fn tick(self: &Rc<Self>) {
        let found: Vec<Change> =
            std::mem::take(&mut *self.found.lock().unwrap_or_else(|e| e.into_inner()));

        for change in found {
            match change {
                Change::Source => self.start_build(),
                Change::Module => self.load_module(),
            }
        }

        self.look_at_build();
    }

    fn start_build(&self) {
        let Some(command) = &self.options.build_command else {
            return;
        };

        // A build that is running is for sources that are not the last: it ends, and another begins.
        self.build.borrow_mut().take();

        let folder = self.options.module.parent().map(Path::to_owned);

        match Build::start(command, folder.as_deref()) {
            Some(build) => {
                *self.build.borrow_mut() = Some(build);
                self.output.set(Vec::new());
                self.status.set(HotReloadStatus::Building);
            }
            None => self.status.set(HotReloadStatus::Failed(
                "the build could not be started".into(),
            )),
        }
    }

    fn look_at_build(&self) {
        let result = self.build.borrow_mut().as_mut().and_then(Build::finished);
        let Some(result) = result else {
            return;
        };

        self.build.borrow_mut().take();

        if result.success {
            // The module is a new file now, which the watcher finds.
            return;
        }

        let first = result
            .output
            .iter()
            .find(|line| !line.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| "the build failed".into());

        self.output.set(result.output);
        self.show_output.set(true);
        self.status.set(HotReloadStatus::Failed(first));
    }

    fn load_module(self: &Rc<Self>) {
        let started = Instant::now();
        let loaded = (self.load.borrow_mut())(&self.options.module, self.options.app_hash);

        match loaded {
            Ok(views) => {
                *self.views.borrow_mut() = Some(views);

                let number = self.count.get() + 1;

                self.count.set(number);
                self.loads.set(vec![number]);
                self.output.set(Vec::new());
                self.status.set(HotReloadStatus::Reloaded(
                    started.elapsed().as_millis() as u64
                ));

                let status = self.status;
                let timer = after(BADGE_SECONDS, move || {
                    if matches!(status.get(), HotReloadStatus::Reloaded(_)) {
                        status.set(HotReloadStatus::Idle);
                    }
                });

                *self.badge_timer.borrow_mut() = Some(timer);
            }
            Err(error) => {
                let first = error
                    .lines()
                    .next()
                    .unwrap_or("the module was refused")
                    .to_owned();

                self.output.set(error.lines().map(str::to_owned).collect());
                self.status.set(HotReloadStatus::Failed(first));
            }
        }
    }

    /// What a load shows, made inside the scope of that load.
    fn shown_view(self: &Rc<Self>) -> View {
        let views = self.views.borrow().clone();
        let Some(views) = views else {
            return waiting();
        };

        match self.options.show {
            HotReloadShow::Root => match &views.root {
                Some(root) => root(),
                None => message("The module has no root view."),
            },
            HotReloadShow::Previews => self.previews_view(views),
        }
    }

    fn previews_view(self: &Rc<Self>, views: ModuleViews) -> View {
        if views.previews.is_empty() {
            return message("The module has no previews.");
        }

        let selected = self.selected;
        let mut list = VStack::new().spacing(2.0);

        for (index, preview) in views.previews.iter().enumerate() {
            list = list.child(Button::new(preview.name.clone(), move || {
                selected.set(index)
            }));
        }

        let previews = Rc::new(views.previews);
        let picked = ForEach::new(
            Prop::from_fn(move || vec![selected.get()]),
            |index| *index,
            move |index| match previews.get(*index) {
                Some(preview) => (preview.make)(),
                None => View::empty(),
            },
        );

        HStack::new()
            .spacing(12.0)
            .child(list.padding(8.0))
            .child(picked)
            .into_view()
    }
}

fn waiting() -> View {
    message("Waiting for the views module…")
}

fn message(text: &'static str) -> View {
    Text::new(text.to_owned()).padding(16.0).into_view()
}

fn badge(inner: &Rc<Inner>) -> View {
    status_badge(inner.status)
}

/// The badge of a status: Building in blue, the error in red, "Reloaded (N ms)" in green, and nothing
/// for the other statuses. The host puts it over what it shows, and so can an app that is patched while
/// it runs.
pub fn status_badge(status: State<HotReloadStatus>) -> View {
    let text = Prop::from_fn(move || match status.get() {
        HotReloadStatus::Building => "Building…".to_owned(),
        HotReloadStatus::Failed(line) => line,
        HotReloadStatus::Reloaded(ms) => format!("Reloaded ({ms} ms)"),
        HotReloadStatus::Waiting | HotReloadStatus::Idle => String::new(),
    });
    let color = Prop::from_fn(move || {
        ShapeStyle::Color(match status.get() {
            HotReloadStatus::Building => Color::new(0.1, 0.4, 0.9, 1.0),
            HotReloadStatus::Failed(_) => Color::new(0.85, 0.15, 0.15, 1.0),
            _ => Color::new(0.1, 0.6, 0.3, 1.0),
        })
    });
    let shown = Prop::from_fn(move || {
        matches!(
            status.get(),
            HotReloadStatus::Building | HotReloadStatus::Failed(_) | HotReloadStatus::Reloaded(_)
        )
    });

    If::new(
        shown,
        Text::new(text)
            .foreground_style(Color::WHITE)
            .padding(6.0)
            .background(color),
    )
    .into_view()
}

fn panel(inner: &Rc<Inner>) -> View {
    let (status, output, show) = (inner.status, inner.output, inner.show_output);
    let visible = Prop::from_fn(move || {
        show.get() && matches!(status.get(), HotReloadStatus::Failed(_)) && !output.get().is_empty()
    });
    let lines = ForEach::new(
        Prop::from_fn(move || output.get().into_iter().enumerate().collect::<Vec<_>>()),
        |(index, _)| *index,
        |(_, line)| Text::new(line.clone()),
    );

    If::new(
        visible,
        VStack::new()
            .spacing(2.0)
            .child(Button::new("Hide", move || show.set(false)))
            .child(lines)
            .padding(8.0)
            .background(Color::new(0.1, 0.1, 0.1, 0.9)),
    )
    .into_view()
}
