//! One plain sentence about what holds a download back, from what was measured. If the
//! numbers do not say it, it says so.

use crate::tune::Learned;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// It is as fast as this line has ever been.
    LineFull,
    /// Each connection has a limit, so more of them helped.
    EachLimited,
    /// More did not help, although this line can do much more.
    SiteLimited,
    /// The site asked dash to be slower.
    Asked,
    /// Much has to be sent twice. The flag says whether that is over Wi-Fi.
    Losing {
        wifi: bool,
    },
    DiskSlow,
    NotSure,
}

/// What is known besides the tests of the tuner.
#[derive(Clone, Copy, Debug, Default)]
pub struct Evidence {
    /// Bytes per second now, and the most that any download reached on this network lately.
    pub speed: f64,
    pub line: Option<f64>,
    /// The share of the time that was spent on writing to the disk.
    pub writing: f64,
    /// The share of what this PC sent that it had to send again.
    pub lost: Option<f64>,
    pub wifi: bool,
}

/// `None` as long as nothing has been measured.
pub fn why(learned: Learned, evidence: Evidence) -> Option<Why> {
    if evidence.speed <= 0. {
        return None;
    }
    let near_line = evidence
        .line
        .is_some_and(|line| evidence.speed >= line * 0.8);
    let below_line = evidence
        .line
        .is_some_and(|line| evidence.speed < line * 0.5);
    Some(if learned.asked {
        Why::Asked
    } else if evidence.writing > 0.7 {
        Why::DiskSlow
    } else if evidence.lost.is_some_and(|lost| lost > 0.03) {
        Why::Losing {
            wifi: evidence.wifi,
        }
    } else if learned.count > 1 && learned.alone > 0. && learned.best > learned.alone * 1.6 {
        Why::EachLimited
    } else if learned.no_more && below_line {
        Why::SiteLimited
    } else if learned.no_more && near_line {
        Why::LineFull
    } else {
        Why::NotSure
    })
}

impl Why {
    /// What the user reads.
    pub fn says(self) -> &'static str {
        match self {
            Self::LineFull => "Your internet connection is full. This is as fast as it goes.",
            Self::EachLimited => {
                "The site limits each connection, so dash uses several. That made it faster."
            }
            Self::SiteLimited => {
                "The site sends slowly. More connections did not help, and yours could do more."
            }
            Self::Asked => "The site asked dash to go slower, and dash does.",
            Self::Losing { wifi: true } => {
                "Your Wi-Fi loses data on the way. Nearer to the router it may go faster."
            }
            Self::Losing { wifi: false } => "Data gets lost on the way, so much is sent twice.",
            Self::DiskSlow => "Your disk is slower than the download.",
            Self::NotSure => "dash cannot tell what limits the speed.",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_numbers_say() {
        let alone = Learned {
            alone: 10e6,
            best: 10.5e6,
            count: 1,
            no_more: true,
            asked: false,
        };
        let at = |speed, line| Evidence {
            speed,
            line,
            ..Evidence::default()
        };
        assert_eq!(why(alone, at(0., None)), None);
        assert_eq!(why(alone, at(10e6, Some(11e6))), Some(Why::LineFull));
        assert_eq!(why(alone, at(10e6, Some(50e6))), Some(Why::SiteLimited));
        // Without anything to compare with, nobody knows.
        assert_eq!(why(alone, at(10e6, None)), Some(Why::NotSure));
        let several = Learned {
            best: 60e6,
            count: 8,
            ..alone
        };
        assert_eq!(why(several, at(60e6, Some(60e6))), Some(Why::EachLimited));
        let asked = Learned {
            asked: true,
            ..several
        };
        assert_eq!(why(asked, at(60e6, None)), Some(Why::Asked));
        let disk = Evidence {
            writing: 0.9,
            ..at(60e6, None)
        };
        assert_eq!(why(alone, disk), Some(Why::DiskSlow));
        let lossy = Evidence {
            lost: Some(0.05),
            wifi: true,
            ..at(5e6, Some(50e6))
        };
        assert_eq!(why(alone, lossy), Some(Why::Losing { wifi: true }));
    }
}
