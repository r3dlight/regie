//! What a track is in the song, read from the name of its file.
//!
//! The name is the only thing that says "lead vocal" for sure: the sound of a voice and that of a
//! saxophone are told apart by models far heavier than this tool, and less reliable than the label
//! its owner put on the file. A role can always be given by hand.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Lead,
    Backing,
    Kick,
    Snare,
    Drums,
    Bass,
    Guitar,
    Keys,
    Other,
}

impl Role {
    pub const ALL: [Role; 9] = [
        Role::Lead,
        Role::Backing,
        Role::Kick,
        Role::Snare,
        Role::Drums,
        Role::Bass,
        Role::Guitar,
        Role::Keys,
        Role::Other,
    ];

    /// The word that names the role on the command line.
    pub fn key(self) -> &'static str {
        match self {
            Role::Lead => "lead",
            Role::Backing => "backing",
            Role::Kick => "kick",
            Role::Snare => "snare",
            Role::Drums => "drums",
            Role::Bass => "bass",
            Role::Guitar => "guitar",
            Role::Keys => "keys",
            Role::Other => "other",
        }
    }

    pub fn from_key(key: &str) -> Option<Role> {
        let key = fold(key);
        Role::ALL
            .into_iter()
            .find(|role| role.key() == key)
            .or(match key.as_str() {
                "voix" | "chant" | "vocal" | "vox" => Some(Role::Lead),
                "choeurs" | "choeur" => Some(Role::Backing),
                "caisse" | "caisseclaire" => Some(Role::Snare),
                "batterie" | "percussions" => Some(Role::Drums),
                "basse" => Some(Role::Bass),
                "guitare" => Some(Role::Guitar),
                "claviers" | "clavier" | "piano" | "synth" => Some(Role::Keys),
                "autre" => Some(Role::Other),
                _ => None,
            })
    }

    /// Colour of the track in the project, so that the families are seen at a glance.
    pub fn colour(self) -> &'static str {
        match self {
            Role::Lead => "#e8a13a",
            Role::Backing => "#d9c65a",
            Role::Kick | Role::Snare | Role::Drums => "#d9534f",
            Role::Bass => "#8e5bd0",
            Role::Guitar => "#4fa3d9",
            Role::Keys => "#4fc28a",
            Role::Other => "#9a9a9a",
        }
    }
}

/// Lower case, without accents.
fn fold(text: &str) -> String {
    let mut folded = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            'à' | 'â' | 'ä' => folded.push('a'),
            'ç' => folded.push('c'),
            'é' | 'è' | 'ê' | 'ë' => folded.push('e'),
            'î' | 'ï' => folded.push('i'),
            'ô' | 'ö' => folded.push('o'),
            'ù' | 'û' | 'ü' => folded.push('u'),
            'œ' => folded.push_str("oe"),
            other => folded.push(other),
        }
    }
    folded
}

/// The words of a file name: split at whatever is not a letter, and where a capital follows a
/// small letter ("LeadVox" is two words).
fn words(name: &str) -> Vec<String> {
    let mut spaced = String::new();
    let mut previous = ' ';
    for c in name.chars() {
        if c.is_uppercase() && previous.is_lowercase() {
            spaced.push(' ');
        }
        spaced.push(if c.is_alphabetic() { c } else { ' ' });
        previous = c;
    }
    fold(&spaced).split_whitespace().map(str::to_string).collect()
}

/// Words that name a role. Those of three letters or fewer must be the whole word; the others may
/// start it ("guitars", "vocals", "drumloop").
const WORDS: [(Role, &[&str]); 8] = [
    (Role::Kick, &["kick", "kik", "bd", "bassdrum", "grossecaisse", "gc"]),
    (
        Role::Snare,
        &["snare", "sn", "sd", "caisseclaire", "cc", "clap", "rimshot"],
    ),
    (
        Role::Drums,
        &[
            "drum",
            "batterie",
            "overhead",
            "oh",
            "hat",
            "hh",
            "hihat",
            "charley",
            "charleston",
            "tom",
            "toms",
            "cymbal",
            "cymbale",
            "ride",
            "crash",
            "perc",
            "shaker",
            "tamb",
            "conga",
            "bongo",
            "room",
            "kit",
            "beat",
            "loop",
            "cajon",
        ],
    ),
    (Role::Bass, &["bass", "basse", "sub", "contrebasse", "upright"]),
    (
        Role::Guitar,
        &[
            "guitar",
            "guitare",
            "gtr",
            "git",
            "gt",
            "acoustic",
            "acoustique",
            "strat",
            "tele",
            "banjo",
            "ukulele",
            "mandolin",
        ],
    ),
    (
        Role::Keys,
        &[
            "piano",
            "keys",
            "key",
            "clavier",
            "rhodes",
            "wurli",
            "organ",
            "orgue",
            "synth",
            "synthe",
            "pad",
            "nappe",
            "strings",
            "cordes",
            "ep",
            "clav",
            "arp",
            "mellotron",
            "accordeon",
            "accordion",
        ],
    ),
    (
        Role::Backing,
        &[
            "bv",
            "bvs",
            "bgv",
            "bgvs",
            "backing",
            "back",
            "choir",
            "choeur",
            "choeurs",
            "chorale",
            "harmony",
            "harmonie",
            "harmonies",
            "double",
            "doubles",
            "dbl",
            "adlib",
            "adlibs",
        ],
    ),
    (
        Role::Lead,
        &[
            "vox",
            "vocal",
            "voc",
            "voix",
            "chant",
            "voice",
            "lead",
            "singer",
            "chanteur",
            "chanteuse",
        ],
    ),
];

/// The role a file name gives its track, `Other` when it says nothing.
///
/// An instrument wins over "lead" or "back" beside it ("lead guitar" is a guitar), and a backing
/// vocal over a vocal.
pub fn from_name(name: &str) -> Role {
    let words = words(name);
    // "bass drum", "grosse caisse", "caisse claire" and "hi hat" in two words.
    let joined: Vec<String> = words.windows(2).map(|pair| pair.concat()).collect();
    for (role, keys) in WORDS {
        let named = |word: &String| {
            keys.iter().any(|key| {
                if key.len() <= 3 {
                    word == key
                } else {
                    word.starts_with(key)
                }
            })
        };
        if words.iter().any(named) || joined.iter().any(|word| keys.contains(&word.as_str())) {
            return role;
        }
    }
    Role::Other
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_names_of_stems_give_their_role() {
        let cases = [
            ("01_Kick In.wav", Role::Kick),
            ("Bass Drum.wav", Role::Kick),
            ("grosse caisse", Role::Kick),
            ("Snare_Top", Role::Snare),
            ("Caisse claire 2", Role::Snare),
            ("OH L", Role::Drums),
            ("HiHat", Role::Drums),
            ("Batterie", Role::Drums),
            ("DrumLoop 170bpm", Role::Drums),
            ("Bass DI", Role::Bass),
            ("Basse", Role::Bass),
            ("SubBass", Role::Bass),
            ("E-Gtr 2", Role::Guitar),
            ("Guitare acoustique", Role::Guitar),
            ("Lead Guitar", Role::Guitar),
            ("Piano", Role::Keys),
            ("Lead Synth", Role::Keys),
            ("Nappe", Role::Keys),
            ("LeadVox", Role::Lead),
            ("Voix lead", Role::Lead),
            ("voix", Role::Lead),
            ("Chant couplet", Role::Lead),
            ("Backing Vox", Role::Backing),
            ("Chœurs", Role::Backing),
            ("Vox Double", Role::Backing),
            ("BGV 3", Role::Backing),
            ("Saxophone", Role::Other),
            ("Audio 7", Role::Other),
        ];
        for (name, role) in cases {
            assert_eq!(from_name(name), role, "{name}");
        }
    }

    #[test]
    fn a_short_word_inside_a_longer_one_names_nothing() {
        // "oh" in "john", "tom" in "bottom", "hat" in "that", "sub" in "subtle", "ep" in "deep".
        for name in ["John", "Bottom", "That one", "Deep", "Cocktail", "Sdf"] {
            assert_eq!(from_name(name), Role::Other, "{name}");
        }
    }

    #[test]
    fn a_role_is_named_in_english_or_in_french_on_the_command_line() {
        for role in Role::ALL {
            assert_eq!(Role::from_key(role.key()), Some(role));
        }
        assert_eq!(Role::from_key("Voix"), Some(Role::Lead));
        assert_eq!(Role::from_key("chœurs"), Some(Role::Backing));
        assert_eq!(Role::from_key("basse"), Some(Role::Bass));
        assert_eq!(Role::from_key("trombone"), None);
    }
}
