//! The assets that the Asset Library showed, in order, for Back and Forward to go through
//! as in a browser. It lasts as long as the editor, and no longer.

use crate::editor::assets::Asset;

/// The most that are remembered.
const KEPT: usize = 100;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Back,
    Forward,
}

#[derive(Default)]
pub struct Visits {
    assets: Vec<Asset>,
    /// The place of the one that shows.
    at: usize,
    /// The place that Back or Forward is going to, until its asset shows: a question may
    /// come first.
    heading: Option<usize>,
}

impl Visits {
    /// Takes note of the asset that shows. One that Back or Forward did not go to is a new
    /// visit, which forgets what was ahead.
    pub fn show(&mut self, shown: Asset) {
        if self.assets.get(self.at) == Some(&shown) {
            return;
        }
        match self.heading.take() {
            Some(place) if self.assets.get(place) == Some(&shown) => self.at = place,
            _ => {
                self.assets.truncate(self.at + 1);
                self.assets.push(shown);
                if self.assets.len() > KEPT {
                    self.assets.remove(0);
                }
                self.at = self.assets.len() - 1;
            }
        }
    }

    /// The nearest place that way, with its asset, that is still `there` and is not the
    /// one that shows.
    pub fn next(
        &self,
        way: Way,
        shown: Option<&Asset>,
        there: impl Fn(&Asset) -> bool,
    ) -> Option<(usize, &Asset)> {
        let places = self.assets.iter().enumerate();
        let goes = |&(_, asset): &(usize, &Asset)| Some(asset) != shown && there(asset);
        match way {
            Way::Back => places.take(self.at).rev().find(goes),
            Way::Forward => places.skip(self.at + 1).find(goes),
        }
    }

    /// The next asset to show is that of `place`, if it is its asset.
    pub fn head_to(&mut self, place: usize) {
        self.heading = Some(place);
    }

    /// The next asset to show was asked for by itself.
    pub fn stay(&mut self) {
        self.heading = None;
    }

    /// Follows an asset that changed its name.
    pub fn rename(&mut self, from: &Asset, to: &Asset) {
        for asset in &mut self.assets {
            if asset == from {
                asset.clone_from(to);
            }
        }
    }
}
