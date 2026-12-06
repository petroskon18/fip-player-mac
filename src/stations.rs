#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Station {
    /// Radio France livemeta station id
    pub id: u32,
    /// Display name
    pub name: &'static str,
    /// Icecast mount prefix (e.g. "fipcultes" -> fipcultes-hifi.aac)
    pub mount: &'static str,
    /// One-line description
    pub tagline: &'static str,
}

pub const STATIONS: &[Station] = &[
    Station { id: 7,   name: "FIP",          mount: "fip",              tagline: "The most eclectic radio in the world" },
    Station { id: 709, name: "Cultes",       mount: "fipcultes",        tagline: "Timeless tracks only" },
    Station { id: 64,  name: "Rock",         mount: "fiprock",          tagline: "From Bowie to Radiohead" },
    Station { id: 65,  name: "Jazz",         mount: "fipjazz",          tagline: "Bebop, afro jazz, bossa, blues" },
    Station { id: 66,  name: "Groove",       mount: "fipgroove",        tagline: "Funk, soul, disco, trip-hop" },
    Station { id: 69,  name: "World",        mount: "fipworld",         tagline: "A trip around the globe" },
    Station { id: 70,  name: "New",          mount: "fipnouveautes",    tagline: "Fresh discoveries" },
    Station { id: 71,  name: "Reggae",       mount: "fipreggae",        tagline: "A journey to Zion and beyond" },
    Station { id: 74,  name: "Electro",      mount: "fipelectro",       tagline: "From Air to Soulwax" },
    Station { id: 77,  name: "Metal",        mount: "fipmetal",         tagline: "From Black Sabbath to Gojira" },
    Station { id: 78,  name: "Pop",          mount: "fippop",           tagline: "Indie, synth-wave, britpop" },
    Station { id: 95,  name: "Hip-Hop",      mount: "fiphiphop",        tagline: "Beats and rhymes" },
    Station { id: 96,  name: "French Songs", mount: "fipsacrefrancais", tagline: "For Francophiles" },
];

impl Station {
    pub fn full_name(&self) -> String {
        if self.id == 7 { "FIP".into() } else { format!("FIP {}", self.name) }
    }
    pub fn stream_url(&self, hifi: bool) -> String {
        if hifi {
            format!("https://icecast.radiofrance.fr/{}-hifi.aac", self.mount)
        } else {
            format!("https://icecast.radiofrance.fr/{}-midfi.mp3", self.mount)
        }
    }
}

pub fn cover_url(uuid: &str, size: u32) -> String {
    format!("https://www.radiofrance.fr/pikapi/images/{uuid}/{size}x{size}")
}
