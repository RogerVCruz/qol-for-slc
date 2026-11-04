//! First-run walkthrough: a small centered window with Back / Next / Skip.
//! Its pages come from the README's "Getting started" section.

use hudhook::imgui::{Condition, Ui};

use super::widgets;
use crate::guide::Page;

#[derive(Debug, Default)]
pub struct Walkthrough {
    pub open: bool,
    page: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Running,
    Finished,
    Skipped,
}

impl Walkthrough {
    pub fn start(&mut self) {
        self.open = true;
        self.page = 0;
    }

    pub fn draw(&mut self, ui: &Ui, pages: &[Page]) -> Outcome {
        if !self.open {
            return Outcome::Running;
        }
        if pages.is_empty() {
            self.open = false;
            return Outcome::Finished;
        }
        self.page = self.page.min(pages.len() - 1);
        let last = pages.len() - 1;
        let page = &pages[self.page];
        let [w, h] = ui.io().display_size;
        let font = ui.current_font_size();

        let mut outcome = Outcome::Running;
        ui.window("Getting started###er_qol_walkthrough")
            .position([w * 0.5, h * 0.5], Condition::Appearing)
            .position_pivot([0.5, 0.5])
            .size([font * 30.0, 0.0], Condition::Always)
            .collapsible(false)
            .resizable(false)
            .build(|| {
                ui.text_disabled(format!("Step {} of {}", self.page + 1, pages.len()));
                ui.text_colored(widgets::ACCENT, &page.title);
                ui.separator();
                widgets::blocks(ui, &page.blocks);
                ui.spacing();
                ui.separator();

                ui.disabled(self.page == 0, || {
                    if ui.button("Back") {
                        self.page -= 1;
                    }
                });
                ui.same_line();
                if self.page < last {
                    if ui.button("Next") {
                        self.page += 1;
                    }
                } else if ui.button("Finish") {
                    outcome = Outcome::Finished;
                }
                ui.same_line();
                if ui.button("Skip guide") {
                    outcome = Outcome::Skipped;
                }
                widgets::help(ui, "Close this walkthrough. You can replay it at any time from the Guide tab.");
            });

        if outcome != Outcome::Running {
            self.open = false;
        }
        outcome
    }
}
