//! What plugins show, and ask the user: which views show now, and the
//! questions that wait for an answer.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    time::Duration,
};

use engine::Due;
use protocol::{
    ErrorCode, Failure, PluginAnswered, PluginAsks, PluginContent, PluginId, PluginQuestion,
    PluginValue, PluginViewIn, ShownView,
};
use tokio::time::Instant;

use crate::{accounts::Request, settings};

/// How many questions of a plugin may wait.
const MOST_QUESTIONS: usize = 5;
/// How many notices a plugin may give, within how long.
const MOST_NOTICES: usize = 5;
const NOTICES_WITHIN: Duration = Duration::from_secs(10);

/// What shows of plugins now.
#[derive(Debug, Default)]
pub(crate) struct Showing {
    /// The views any interface shows.
    views: BTreeSet<PluginViewIn>,
    /// What those of them show that all look at together, also who looks
    /// apart: their plugin does not tell them from each other.
    shared: BTreeMap<PluginViewIn, PluginContent>,
    /// The oldest first, each with what waits for its answer.
    questions: Vec<(PluginAsks, Waits)>,
    /// How many questions there were.
    asked: u64,
}

/// What waits for the user's answer to a question.
#[derive(Debug)]
pub(crate) enum Waits {
    /// The plugin that asked: the answer is due to it.
    Asked(Due),
    /// A change floon makes for it on the web once the user allows it; what
    /// comes of that is due.
    Change(Box<Request>, Due),
}

impl Waits {
    fn fail(self, code: ErrorCode, why: &str) {
        let (Self::Asked(due) | Self::Change(_, due)) = self;
        due.fail(code, why);
    }
}

impl Showing {
    /// Takes the views that show now; gives those that came to a shared one,
    /// with what that shows, as its plugin hears of nothing new.
    pub(crate) fn set_views(
        &mut self,
        views: BTreeSet<PluginViewIn>,
    ) -> Vec<(PluginViewIn, PluginContent)> {
        let before = std::mem::replace(&mut self.views, views);
        let all: BTreeSet<_> = self.views.iter().map(together).collect();
        self.shared.retain(|view, _| all.contains(view));
        let came = self.views.difference(&before);
        came.filter_map(|view| Some((view.clone(), self.shared.get(&together(view))?.clone())))
            .collect()
    }

    /// Takes what the shared view `at` shows; gives all views that show it.
    pub(crate) fn share(&mut self, at: &PluginViewIn, content: PluginContent) -> Vec<PluginViewIn> {
        let at = together(at);
        let all: Vec<_> = self.views.iter().filter(|view| together(view) == at).cloned().collect();
        if !all.is_empty() {
            self.shared.insert(at, content);
        }
        all
    }

    /// Forgets what the shared views of `plugin` show, as it ended.
    pub(crate) fn forget(&mut self, plugin: &PluginId) {
        self.shared.retain(|view, _| view.view.plugin != *plugin);
    }

    /// The views of `plugin` that show.
    pub(crate) fn views_of(&self, plugin: &PluginId) -> Vec<ShownView> {
        let of = self.views.iter().filter(|shown| shown.view.plugin == *plugin);
        of.map(|shown| ShownView {
            view: shown.view.view.clone(),
            project: shown.project,
            apart: shown.apart.clone(),
        })
        .collect()
    }

    /// Has the user asked `question`, for what `waits` for the answer.
    pub(crate) fn ask(&mut self, plugin: &PluginId, asked: PluginQuestion, waits: Waits) {
        let waiting = self.questions.iter().filter(|(asks, _)| asks.plugin == *plugin).count();
        if waiting >= MOST_QUESTIONS {
            let why = format!("{MOST_QUESTIONS} questions wait for the user already");
            return waits.fail(ErrorCode::PluginRefused, &why);
        }
        self.asked += 1;
        let asks = PluginAsks { question: self.asked, plugin: plugin.clone(), asked };
        self.questions.push((asks, waits));
    }

    /// Takes the user's answer to `question`; gives it with what waited for
    /// it.
    pub(crate) fn answer(
        &mut self,
        question: u64,
        values: Option<BTreeMap<String, PluginValue>>,
    ) -> Result<(Waits, PluginAnswered), Failure> {
        let at = self.questions.iter().position(|(asks, _)| asks.question == question);
        let at = at.ok_or_else(|| Failure::new(ErrorCode::NotFound, "It is answered already"))?;
        let confirmed = values.is_some();
        let mut values = values.unwrap_or_default();
        // An empty text is none.
        values.retain(|_, value| *value != PluginValue::Text(String::new()));
        for (id, value) in &values {
            let fields = &self.questions[at].0.asked.fields;
            let refused = |why| Failure::new(ErrorCode::PluginRefused, why);
            let field = fields.iter().find(|field| field.id == *id);
            let field = field.ok_or_else(|| refused(format!("It asks for no {id}")))?;
            settings::fits(field.kind, &field.options, value)
                .map_err(|why| refused(format!("{} is {why}", field.title)))?;
        }
        let (_, waits) = self.questions.remove(at);
        Ok((waits, PluginAnswered { confirmed, values }))
    }

    /// Drops the questions of `plugin`, which waits for no answer any more;
    /// whether there were any.
    pub(crate) fn drop_questions(&mut self, plugin: &PluginId) -> bool {
        let of_it = self.questions.extract_if(.., |(asks, _)| asks.plugin == *plugin);
        of_it
            .map(|(_, waits)| waits.fail(ErrorCode::PluginRefused, "It is asked no longer"))
            .count()
            > 0
    }

    pub(crate) fn questions(&self) -> Vec<PluginAsks> {
        self.questions.iter().map(|(asks, _)| asks.clone()).collect()
    }
}

/// The view that `view`, which may be somebody's own, is one of.
fn together(view: &PluginViewIn) -> PluginViewIn {
    PluginViewIn { apart: None, ..view.clone() }
}

/// When a plugin gave its last notices.
#[derive(Debug, Default)]
pub(crate) struct Notices(VecDeque<Instant>);

impl Notices {
    /// Whether it may give one more now, which counts.
    pub(crate) fn may(&mut self) -> bool {
        self.0.retain(|given| given.elapsed() < NOTICES_WITHIN);
        let may = self.0.len() < MOST_NOTICES;
        if may {
            self.0.push_back(Instant::now());
        }
        may
    }
}

#[test]
fn who_comes_to_a_shared_view_sees_what_it_shows() {
    let plugin = PluginId("php".into());
    let view = protocol::PluginView { plugin: plugin.clone(), view: "a".into() };
    let window = PluginViewIn { view, project: model::ProjectId::new(), apart: None };
    let own = PluginViewIn { apart: Some("1".into()), ..window.clone() };
    let content = PluginContent::Failed("x".into());
    let mut showing = Showing::default();
    assert_eq!(showing.set_views([window.clone()].into()), []);
    assert_eq!(showing.share(&window, content.clone()), std::slice::from_ref(&window));
    let both = BTreeSet::from([window.clone(), own.clone()]);
    assert_eq!(showing.set_views(both.clone()), [(own.clone(), content.clone())]);
    assert_eq!(showing.set_views(both.clone()), []);
    assert_eq!(showing.share(&window, content.clone()).len(), 2);
    // Nobody looked for a while, or it ended: it is told anew.
    showing.set_views(BTreeSet::new());
    assert_eq!(showing.set_views([own.clone()].into()), []);
    showing.share(&own, content);
    showing.forget(&plugin);
    assert_eq!(showing.set_views(both), []);
}
