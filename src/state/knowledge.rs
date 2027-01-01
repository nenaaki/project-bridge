//! 1 つの作業場所の、ナレッジのつながり。図のウィンドウごとに 1 つ持つ。

use gpui::Context;

use super::{Fact, run_in_background};
use crate::knowledge::{self, Links};
use crate::local::Location;

pub struct KnowledgeState {
    location: Location,
    /// 読んだつながり（バンドルがなければ中は None）
    links: Fact<Option<Links>>,
}

impl KnowledgeState {
    pub fn new(location: Location, cx: &mut Context<Self>) -> Self {
        let mut state = Self {
            location,
            links: None,
        };
        state.load(cx);
        state
    }

    pub fn location(&self) -> &Location {
        &self.location
    }

    pub fn links(&self) -> &Fact<Option<Links>> {
        &self.links
    }

    /// 読み直す。読めるまでは、前のものを出したままにする
    pub fn load(&mut self, cx: &mut Context<Self>) {
        let location = self.location.clone();
        run_in_background(
            cx,
            move || knowledge::read_links(&location),
            |state, links, _| state.links = Some(links),
        );
    }
}
