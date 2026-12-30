use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_SEED: u32 = 999_999;
pub const PROMPT_LIMIT: usize = 1_200;

macro_rules! attribute {
    ($name:ident { $($variant:ident),+ }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "lowercase")]
        pub enum $name { $($variant),+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub fn label(self) -> &'static str {
                match self { $(Self::$variant => stringify!($variant)),+ }
            }

            fn pick(rng: &mut Noise) -> Self {
                Self::ALL[rng.next() as usize % Self::ALL.len()]
            }
        }
    };
}

attribute!(Palette {
    Lagoon,
    Berry,
    Honey,
    Fern,
    Moon,
    Ember
});
attribute!(Shell {
    Bubble,
    Boxy,
    Facet,
    Dome
});
attribute!(Crown {
    Sprout,
    Beacon,
    Twin,
    Fins,
    Plain
});
attribute!(Eyes {
    Round,
    Joy,
    Spark,
    Pixel,
    Wink
});
attribute!(Mouth {
    Smile,
    Wave,
    Calm,
    Ooh
});
attribute!(Badge {
    Star,
    Bolt,
    Leaf,
    Gem,
    Dots
});
attribute!(Backdrop {
    Orbit,
    Bubbles,
    Stripes,
    Solid,
    Clear
});

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Features {
    pub palette: Palette,
    pub shell: Shell,
    pub crown: Crown,
    pub eyes: Eyes,
    pub mouth: Mouth,
    pub badge: Badge,
    pub background: Backdrop,
}

impl Features {
    pub fn schema() -> Value {
        let choices = |v: Value| json!({"type":"string", "enum":v});
        let properties = json!({
            "palette": choices(json!(Palette::ALL)),
            "shell": choices(json!(Shell::ALL)),
            "crown": choices(json!(Crown::ALL)),
            "eyes": choices(json!(Eyes::ALL)),
            "mouth": choices(json!(Mouth::ALL)),
            "badge": choices(json!(Badge::ALL)),
            "background": choices(json!(Backdrop::ALL)),
        });
        let required: Vec<_> = properties.as_object().unwrap().keys().collect();
        json!({
            "type":"object", "additionalProperties":false,
            "required":required, "properties":properties,
        })
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let fail = "Not a valid set of robot features. Try a shorter description or another model.";
        if text.len() > 2048 {
            return Err(fail.into());
        }
        let raw: Value = serde_json::from_str(text).map_err(|_| fail)?;
        if !raw
            .as_object()
            .is_some_and(|o| o.values().all(Value::is_string))
        {
            return Err(fail.into());
        }
        // Parse the original text, not the Value: duplicate keys must fail too.
        serde_json::from_str(text).map_err(|_| fail.into())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Design {
    pub seed: u32,
    pub features: Features,
}

impl Default for Design {
    fn default() -> Self {
        Self {
            seed: 43826,
            features: Features {
                palette: Palette::Lagoon,
                shell: Shell::Bubble,
                crown: Crown::Sprout,
                eyes: Eyes::Round,
                mouth: Mouth::Smile,
                badge: Badge::Star,
                background: Backdrop::Orbit,
            },
        }
    }
}

impl Design {
    pub fn variation(self) -> Self {
        Self {
            seed: (self.seed + 1) % (MAX_SEED + 1),
            ..self
        }
    }

    pub fn randomize(self) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u32;
        let mut rng = Noise::new(now ^ self.seed);
        Self {
            seed: (self.seed + 1 + rng.next() % MAX_SEED) % (MAX_SEED + 1),
            features: Features {
                palette: Palette::pick(&mut rng),
                shell: Shell::pick(&mut rng),
                crown: Crown::pick(&mut rng),
                eyes: Eyes::pick(&mut rng),
                mouth: Mouth::pick(&mut rng),
                badge: Badge::pick(&mut rng),
                background: Backdrop::pick(&mut rng),
            },
        }
    }

    pub fn description(self) -> String {
        let f = self.features;
        format!(
            "{} · {} · {} · Seed {}",
            f.palette.label(),
            f.shell.label(),
            f.crown.label(),
            self.seed
        )
    }
}

pub struct Noise(u32);

impl Noise {
    pub fn new(seed: u32) -> Self {
        Self(seed ^ 0x96bc_a23d)
    }

    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9);
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^ (x << 5)
    }

    pub fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * ((self.next() % 10_000) as f32 / 10_000.)
    }
}

#[derive(Default)]
pub struct Editor {
    pub current: Design,
    pub entry_id: Option<u16>,
    saved: Design,
    undo: Vec<Design>,
    redo: Vec<Design>,
}

impl Editor {
    pub fn changed(&self) -> bool {
        self.current != self.saved
    }

    pub fn apply(&mut self, next: Design) {
        if next == self.current {
            return;
        }
        if self.undo.len() == 80 {
            self.undo.remove(0);
        }
        self.undo.push(self.current);
        self.current = next;
        self.redo.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        if let Some(prev) = self.undo.pop() {
            self.redo.push(self.current);
            self.current = prev;
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(self.current);
            self.current = next;
        }
    }

    pub fn mark_saved(&mut self, id: u16) {
        self.saved = self.current;
        self.entry_id = Some(id);
    }

    pub fn open(&mut self, id: u16, design: Design) {
        self.current = design;
        self.mark_saved(id);
        self.undo.clear();
        self.redo.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_results_must_be_exact_typed_objects() {
        let f = Design::default().features;
        let text = serde_json::to_string(&f).unwrap();
        assert_eq!(Features::parse(&text).unwrap(), f);
        for bad in [
            format!("```json\n{text}\n```"),
            text.replace("\"bubble\"", "\"human\""),
            text.replace("\"round\"", "{\"round\":null}"),
            text.replacen('{', "{\"seed\":35,", 1),
            text.replacen('{', "{\"shell\":\"boxy\",", 1),
            text.replace("\"eyes\":\"round\",", ""),
            r#"["lagoon","bubble","sprout","round","smile","star","orbit"]"#.to_string(),
            r#"{"asset":"https://invalid.example/robot"}"#.to_string(),
        ] {
            assert!(Features::parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn applying_a_suggestion_or_variation_is_reversible() {
        let mut editor = Editor::default();
        let mut suggestion = editor.current;
        suggestion.features.mouth = Mouth::Ooh;
        editor.apply(suggestion);
        editor.mark_saved(1);
        editor.apply(suggestion.variation());
        assert!(editor.changed());
        assert_eq!(editor.current.features, suggestion.features);
        editor.undo();
        assert!(!editor.changed());
        editor.redo();
        assert_eq!(editor.current, suggestion.variation());
        editor.open(2, Design::default());
        assert!(!editor.can_undo() && !editor.can_redo());
    }
}
