//! What a widget's attributes say: the values, the accessors' references, the flat index over the embedded layouts (`LayoutScreen`).

use super::*;

impl LayoutScreen {
    /// The widgets the screen does not draw: the classes whose content comes from the executable,
    /// plus any `NFS5.CarLogo` the caller has not bound a car to yet.
    pub fn unrendered(&self) -> Vec<(String, usize)> {
        let mut out = self.unrendered.clone();
        for (class, bound) in [("NFS5.CarLogo", &self.logos.keys().copied().collect::<Vec<_>>()), ("NFS5.ListBox", &self.lists.keys().copied().collect::<Vec<_>>())] {
            let n = self.layout.elements.iter().enumerate().filter(|(i, e)| e.class == class && !bound.contains(i)).count();
            if n > 0 {
                out.push((class.to_string(), n));
            }
        }
        out.sort();
        out
    }

    /// The same, but naming each widget's own `accessor` / `othersource` so a sweep can tell an
    /// unimplemented source from a list that is simply empty in the current state.
    pub fn unrendered_sources(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (class, bound) in [("NFS5.CarLogo", self.logos.keys().copied().collect::<Vec<_>>()), ("NFS5.ListBox", self.lists.keys().copied().collect::<Vec<_>>())] {
            for (i, e) in self.layout.elements.iter().enumerate() {
                if e.class == class && !bound.contains(&i) {
                    let src = self
                        .attr(e, "accessor")
                        .filter(|v| !v.is_empty())
                        .or_else(|| self.attr(e, "othersource").filter(|v| !v.is_empty()))
                        .unwrap_or("(none)")
                        .to_string();
                    out.push((class.to_string(), src));
                }
            }
        }
        out.sort();
        out
    }

    /// The value of a widget attribute: the `.lay` block's own key when it carries one, otherwise
    /// the default in the class's `.ctr` template (`RE/notes/controls.md` §2). A key the block
    /// leaves empty counts as absent, which is how the shipped files spell "use the default"
    /// (`selectmode=`, `disablesound=`).
    pub fn attr<'a>(&'a self, e: &'a nfs_formats::lay::Element, key: &str) -> Option<&'a str> {
        if let Some(v) = e.get(key).filter(|v| !v.is_empty()) {
            return Some(v);
        }
        self.controls.get(&e.class)?.default_of(key).filter(|v| !v.is_empty())
    }

    pub(super) fn attr_num(&self, e: &nfs_formats::lay::Element, key: &str) -> Option<f64> {
        let v = self.attr(e, key)?.trim();
        match v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")) {
            Some(h) => u64::from_str_radix(h, 16).ok().map(|n| n as f64),
            None => v.parse().ok(),
        }
    }

    /// The element's index in this screen's own layout, when it is one of its elements.
    pub(super) fn element_index(&self, e: &nfs_formats::lay::Element) -> Option<usize> {
        let els = &self.layout.elements;
        let size = std::mem::size_of::<nfs_formats::lay::Element>();
        let off = (e as *const nfs_formats::lay::Element as usize).checked_sub(els.as_ptr() as usize)?;
        (off % size == 0 && off / size < els.len()).then_some(off / size)
    }

    /// Forget every memoised evaluation — after `shapes` or `watch_text` changed.
    pub(in crate) fn eval_memo_clear(&self) {
        let mut m = self.eval_memo.borrow_mut();
        m.pair.clear();
        m.one.clear();
    }

    /// `nfs_formats::ctr::eval_pair(v, &|n| self.reference(e, n, depth))`, memoised (see
    /// [`eval_memo`](Self::eval_memo)); an element that is not one of this screen's is evaluated
    /// directly.
    pub(in crate) fn ev_pair(&self, e: &nfs_formats::lay::Element, v: &str, depth: u32) -> Option<(i32, i32)> {
        let Some(i) = self.element_index(e) else {
            return nfs_formats::ctr::eval_pair(v, &|n| self.reference(e, n, depth));
        };
        let hit = self.eval_memo.borrow().pair.get(&(i, depth)).and_then(|m| m.get(v)).copied();
        if let Some(r) = hit {
            return r;
        }
        let r = nfs_formats::ctr::eval_pair(v, &|n| self.reference(e, n, depth));
        self.eval_memo.borrow_mut().pair.entry((i, depth)).or_default().insert(v.to_string(), r);
        r
    }

    /// `nfs_formats::ctr::eval(v, &|n| self.reference(e, n, depth))`, memoised like [`ev_pair`](Self::ev_pair).
    pub(in crate) fn ev(&self, e: &nfs_formats::lay::Element, v: &str, depth: u32) -> i32 {
        let Some(i) = self.element_index(e) else {
            return nfs_formats::ctr::eval(v, &|n| self.reference(e, n, depth));
        };
        let hit = self.eval_memo.borrow().one.get(&(i, depth)).and_then(|m| m.get(v)).copied();
        if let Some(r) = hit {
            return r;
        }
        let r = nfs_formats::ctr::eval(v, &|n| self.reference(e, n, depth));
        self.eval_memo.borrow_mut().one.entry((i, depth)).or_default().insert(v.to_string(), r);
        r
    }

    /// One name of a `.ctr` expression, answered the way the macro dictionary `[0x69CAF8]`
    /// answers it: with the **text** a part published, which the evaluator splices in and expands
    /// again (`nfs_formats::expr`). What is in the dictionary:
    ///
    /// * **`<part>.<attr>`** for every attribute of every part — `Attribute::slot3` 0x52C140
    ///   defines it as the attribute's string `[attr+0x10]` (0x52C1E3), which is the `.lay`
    ///   block's value for the attribute's screen key when it may be overridden (0x52C000) and
    ///   the template's `<attr>.value` otherwise. The `DATA` part is called `data`, so this is
    ///   `data.width` too — and only for an attribute its `attributes.value` **declares**;
    /// * a **point** attribute (`pos`, `size`) instead defines `<part>.<attr>.x` and `.width` as
    ///   the text before its first comma and `.y` and `.height` as all of the text after it, and
    ///   **nothing** — not even the bare name — when the text has no comma (`PointAttribute::slot3`
    ///   0x5277F0: `strchr` at 0x527814, `je 0x527B68`; the four `0x52DC20` at 0x52794F,
    ///   0x527A81, 0x527AE4, 0x527B43).
    ///
    /// A name that is not there is [`Macro::Undefined`](nfs_formats::ctr::Macro::Undefined) and
    /// reads 0: `BottomBarButton.ctr`'s `data.area`, `ChatDisplayBox.ctr`'s `backrect.*`,
    /// `Tab Button.ctr`'s `data.height`.
    ///
    /// Two answers are the port's own, as before: `control.size.*` is the widget's box as this
    /// port computes it (which prefix the original gives the control's own attributes was not
    /// traced — no shipped expression names any other `control.` attribute, so every other one is
    /// `Undefined`); and a `SHAPE` part's `size` the template leaves empty is its art's (the pack
    /// loader's 0x5276E0 at 0x4E6EE2) — and a **text** part's `size` is always its text's truncated
    /// measure, which its load 0x4E7160 writes over the attribute and the next update publishes
    /// (`part_extent`, `part_text`; CONFIRMED 2026-09-26, correcting "no code publishes a
    /// measured size").
    ///
    /// **There is no unanswerable name** (closed 2026-10-02: the evaluator's port-only
    /// value is gone, `nfs_formats::expr`). Every name has the answer the original gives: a part
    /// attribute with no value anywhere is the attribute's constructor string (`"0"` for an `INT`,
    /// empty otherwise, as `data.<attr>` below), a point with no text defines nothing (`Undefined`,
    /// 0x5277F0), a drawable part with nothing to measure keeps its empty `size`. The one stop the
    /// port still has is the **cycle guard**: the original has no recursion (its attributes hold
    /// the values of the last update), this port evaluates by recursion and stops a chain deeper
    /// than five with the value an attribute has before any update published it — `"0"`. No shipped
    /// template reaches it (0 over all 98 layouts). Names are
    /// matched without regard to case; the original's dictionary is
    /// case-sensitive (`std::map` over `memcmp`, 0x4242C0), and every reference in the 72
    /// shipped templates matches its definition exactly, so the two agree on the data.
    pub(super) fn reference(&self, e: &nfs_formats::lay::Element, name: &str, depth: u32) -> nfs_formats::ctr::Macro {
        use nfs_formats::ctr::Macro;
        let lowered;
        let name: &str = if name.bytes().any(|b| b.is_ascii_uppercase() || !b.is_ascii()) {
            lowered = name.to_lowercase();
            &lowered
        } else {
            name
        };
        // every identifier of the text comes here, `x1f` of a `0x1f` included
        let Some((head, rest)) = name.split_once('.') else { return Macro::Undefined };
        if head == "control" {
            if depth > 4 {
                return Macro::Text("0".into());
            }
            let (bw, bh) = self.box_of(e, depth + 1);
            return match rest {
                "size.width" => Macro::Text((bw as i32).to_string()),
                "size.height" => Macro::Text((bh as i32).to_string()),
                _ => Macro::Undefined,
            };
        }
        let Some(c) = self.controls.get(&e.class) else { return Macro::Undefined };
        let Some(part) = c.part(head) else { return Macro::Undefined };
        let point = |key: &str, field: &str, text: &str| -> Macro {
            let Some((x, y)) = text.split_once(',') else { return Macro::Undefined };
            match field {
                "x" | "width" => Macro::Text(x.to_string()),
                "y" | "height" => Macro::Text(y.to_string()),
                _ => {
                    let _ = key;
                    Macro::Undefined
                }
            }
        };
        if part.kind() == nfs_formats::ctr::PartKind::Data {
            // `data.<attr>`: declared attributes only — every shipped one is an `INT`, a `COLOR`
            // or a `STRING`, none a point, so a dotted field after it names nothing
            if rest.contains('.') || !part.attributes.iter().any(|a| a == rest) {
                return Macro::Undefined;
            }
            return match self.part_attr(e, part, rest) {
                Some(t) => Macro::Text(t.to_string()),
                // declared with no value anywhere: the attribute's constructor string — `"%d"` of
                // 0 for an INT (0x52B744 → 0x527140 → 0x5242E0), taken as empty for the others
                None if part.ty(rest).is_some_and(|t| t.trim().eq_ignore_ascii_case("INT")) => Macro::Text("0".into()),
                None => Macro::Text(String::new()),
            };
        }
        let (key, field) = match rest.split_once('.') {
            Some((k, f)) => (k, Some(f)),
            None => (rest, None),
        };
        let is_point = key == "pos" || key == "size";
        let text_part = matches!(part.kind(), nfs_formats::ctr::PartKind::Text | nfs_formats::ctr::PartKind::LocalizedText);
        match (field, is_point) {
            // a text part's `text` is what it holds — for `LOCALIZEDTEXT` the string its load
            // wrote from `stringID` (0x4E66E0 → `[+0x170]`, the string `Attribute::slot3`
            // publishes)
            (None, false) if text_part && key == "text" => Macro::Text(self.part_text(e, part, depth + 1)),
            // …and its `size` is always that text's truncated measure: 0x4E7160 writes it over
            // whatever the template or the block gave (0x4E72A0), and the update 0x5256F0
            // publishes it (`Part::slot3`, 0x5257CD) before the parts are evaluated again — which
            // is why every tick that changes a watch's text runs the update **twice** (0x4BD349,
            // 0x4BD350), and the input box's bind too (0x4CC577 / 0x4CC57E)
            (Some(f), true) if text_part && key == "size" => match self.measured(e, part, depth) {
                Some((w, h)) => point(key, f, &format!("{},{}", w as i32, h as i32)),
                None => Macro::Undefined,
            },
            // an attribute with no value anywhere is its constructor string, as for `data.` above
            (None, false) => match self.part_attr(e, part, key) {
                Some(t) => Macro::Text(t.to_string()),
                None if part.ty(key).is_some_and(|t| t.trim().eq_ignore_ascii_case("INT")) => Macro::Text("0".into()),
                None => Macro::Text(String::new()),
            },
            (Some(f), true) => match self.part_attr(e, part, key) {
                Some(t) => point(key, f, t),
                // A drawable part's `size` is the extent of **what it draws** when the template
                // does not give it one: `Picture.ctr`'s picture part and `BottomBarButton.ctr`'s
                // label both carry `size.flags=HIDDEN|READONLY` and no `size.value` at all, and
                // the bar button's own position is written over `label.size.width +
                // picture.size.width`. A measured extent is only for an explicit
                // `<part>.size.*` reference, never for the widget's own box: `Label.ctr`'s
                // `size.value` is `label.size.width*2,…`, and letting that resolve would give
                // every label a box twice its text and move it, because this port implements the
                // alignment rule as an anchor in the box (`layouts.md` §2.1).
                None if key == "size" => match self.measured(e, part, depth) {
                    Some((w, h)) => point(key, f, &format!("{},{}", w as i32, h as i32)),
                    None => Macro::Undefined,
                },
                // a point with no text defines nothing (0x5277F0)
                None => Macro::Undefined,
            },
            _ => Macro::Undefined,
        }
    }

    /// A part's extent for a `size` reference, behind the cycle guard.
    pub(super) fn measured(&self, e: &nfs_formats::lay::Element, part: &nfs_formats::ctr::Part, depth: u32) -> Option<(f64, f64)> {
        if depth > 4 {
            return None;
        }
        self.part_extent(e, part, depth)
    }

    /// Every `NFS5.GouraudIndicatorBar` and the source it reads. `FEGouraudIndicatorBar`'s
    /// constructor takes both keys (0x4CA24F `data.othersource`, 0x4CA27E `data.accessor`) and its
    /// value getter tries the `othersource` names first, falling through to the accessor at
    /// 0x4CA974. The flag says which of the two the name came from.
    /// How many index slots this screen occupies: its own widgets, then every layout its panels
    /// and tab strips embed, in widget order. Binding a screen's content is keyed by widget index
    /// (`set_bar`, `set_list_rows`, …), and a panel's sub-layout is as much a part of the screen as
    /// the widgets beside it — the audio sliders of `Options.lay` live in `audioreal.lay`, three
    /// files down. This flattening is what lets one index reach them.
    pub(super) fn span(&self) -> usize {
        self.layout.elements.len() + self.groups.values().map(|g| g.span()).sum::<usize>()
    }

    /// Every embedded screen with the index its own slot 0 sits at, in widget order.
    pub(super) fn group_spans(&self) -> Vec<(usize, &LayoutScreen)> {
        let mut keys: Vec<usize> = self.groups.keys().copied().collect();
        keys.sort_unstable();
        let mut base = self.layout.elements.len();
        let mut out = Vec::new();
        for k in keys {
            let g = &self.groups[&k];
            out.push((base, g.as_ref()));
            base += g.span();
        }
        out
    }

    /// Which embedded screen an index belongs to, and its index there. `None` means this screen's
    /// own — an index past the end routes nowhere and every setter drops it.
    pub(super) fn route(&self, index: usize) -> Option<(usize, usize)> {
        if index < self.layout.elements.len() {
            return None;
        }
        let mut keys: Vec<usize> = self.groups.keys().copied().collect();
        keys.sort_unstable();
        let mut base = self.layout.elements.len();
        for k in keys {
            let span = self.groups[&k].span();
            if index < base + span {
                return Some((k, index - base));
            }
            base += span;
        }
        None
    }

    /// The flat index (the one [`Self::tab_click`] takes) of the `nth` (0-based, in file order,
    /// depth-first) widget named `name`, here or in an embedded layout — for the `NFS_FE_TAB`
    /// diagnostic. `nth` exists because several shipped tab strips give every button in the
    /// strip the same `name` — `controllertabs.lay`'s five buttons are all `ID_TABBUTTON`,
    /// `graphicstabs.lay`'s two are too — where only `showcasetabs.lay` and `optiontabs.lay`
    /// name each of their buttons uniquely. The original never needs to pick one by name; its
    /// own click is a screen coordinate, so a name collision is invisible to it.
    pub fn flat_index_of(&self, name: &str, nth: usize) -> Option<usize> {
        self.flat_index_of_skip(name, nth).1
    }

    /// `flat_index_of`'s recursion: the index found, or how many more matches were skipped over
    /// without yet reaching `nth`, so the caller above can keep counting into the next group.
    pub(super) fn flat_index_of_skip(&self, name: &str, mut skip: usize) -> (usize, Option<usize>) {
        for (i, e) in self.layout.elements.iter().enumerate() {
            if e.name.eq_ignore_ascii_case(name) {
                if skip == 0 {
                    return (0, Some(i));
                }
                skip -= 1;
            }
        }
        let mut keys: Vec<usize> = self.groups.keys().copied().collect();
        keys.sort_unstable();
        let mut base = self.layout.elements.len();
        for k in keys {
            let g = &self.groups[&k];
            let (rem, found) = g.flat_index_of_skip(name, skip);
            if let Some(j) = found {
                return (0, Some(base + j));
            }
            skip = rem;
            base += g.span();
        }
        (skip, None)
    }

    pub fn indicator_bars(&self) -> Vec<(usize, String, bool)> {
        self.layout
            .elements
            .iter()
            .enumerate()
            .filter(|(_, e)| e.class == "NFS5.GouraudIndicatorBar")
            .filter_map(|(index, e)| {
                match e.get("othersource").filter(|a| !a.is_empty()) {
                    Some(a) => Some((index, a.to_string(), true)),
                    None => e.get("accessor").filter(|a| !a.is_empty()).map(|a| (index, a.to_string(), false)),
                }
            })
            .chain(self.group_spans().into_iter().flat_map(|(base, g)| g.indicator_bars().into_iter().map(move |(i, a, o)| (i + base, a, o))))
            .collect()
    }

    /// Every `NFS5.CarSettingSlider` and the accessor it watches, in the flattened index space.
    pub fn car_setting_sliders(&self) -> Vec<(usize, String)> {
        self.layout
            .elements
            .iter()
            .enumerate()
            .filter(|(_, e)| e.class == "NFS5.CarSettingSlider")
            .filter_map(|(index, e)| e.get("accessor").filter(|a| !a.is_empty()).map(|a| (index, a.to_string())))
            .chain(self.group_spans().into_iter().flat_map(|(base, g)| g.car_setting_sliders().into_iter().map(move |(i, a)| (i + base, a))))
            .collect()
    }

    /// The screen's `NFS5.CheckBox`es and the `data.boolAccessor` each one watches — the string
    /// its bind looks up at 0x4C3639 and keeps in `[this+0x144]`, whose value `FECheckBox::refresh`
    /// 0x4C3730 turns into the `onIndex` / `offIndex` entry it draws. §4.96.
    pub fn check_boxes(&self) -> Vec<(usize, String)> {
        let mut out: Vec<(usize, String)> = self
            .layout
            .elements
            .iter()
            .enumerate()
            .filter(|(_, e)| e.class == "NFS5.CheckBox")
            .filter_map(|(i, e)| e.get("boolaccessor").filter(|a| !a.is_empty()).map(|a| (i, a.to_string())))
            .collect();
        let mut keys: Vec<usize> = self.groups.keys().copied().collect();
        keys.sort_unstable();
        let mut base = self.layout.elements.len();
        for k in keys {
            for (i, a) in self.groups[&k].check_boxes() {
                out.push((base + i, a));
            }
            base += self.groups[&k].span();
        }
        out
    }

    /// Tick or untick one `NFS5.CheckBox`.
    pub fn set_check(&mut self, index: usize, value: Option<bool>) {
        if let Some((k, j)) = self.route(index) {
            if let Some(g) = self.groups.get_mut(&k) {
                g.set_check(j, value);
            }
            return;
        }
        match value {
            Some(v) => self.checks.insert(index, v),
            None => self.checks.remove(&index),
        };
    }

    /// Put one slider's knob where its accessor is: the index it is on and how many entries its
    /// list has. Without it the knob sits at the track's left end.
    pub fn set_knob(&mut self, index: usize, value: Option<(i32, i32)>) {
        if let Some((k, j)) = self.route(index) {
            if let Some(g) = self.groups.get_mut(&k) {
                g.set_knob(j, value);
            }
            return;
        }
        match value {
            Some(v) => self.knobs.insert(index, v),
            None => self.knobs.remove(&index),
        };
    }

    /// Give one indicator bar its value, or `None` to leave it blank.
    pub fn set_bar(&mut self, index: usize, value: Option<i32>) {
        if let Some((k, j)) = self.route(index) {
            if let Some(g) = self.groups.get_mut(&k) {
                g.set_bar(j, value);
            }
            return;
        }
        match value {
            Some(v) => self.bars.insert(index, v),
            None => self.bars.remove(&index),
        };
    }
}
