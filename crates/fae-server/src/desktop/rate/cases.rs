//! Everything that can happen to a connection, and what people should still see then. Each case sends pictures of
//! a screen through a simulated connection, to a simulated client.

use super::*;

/// What happens at some time, in seconds from the start.
type Over<T> = fn(f64) -> T;

/// A connection, as it is at each time.
#[derive(Clone, Copy)]
struct Link {
    /// Kilobits per second. Zero if nothing gets through.
    carries: Over<f64>,
    /// The time to the client and back, in seconds.
    round_trip: Over<f64>,
    /// So much longer, for some.
    uneven: f64,
    /// One picture out of so many loses a packet, and arrives a round trip later. Zero for none.
    loses: u32,
    /// What others have waiting in the same router, in seconds.
    others: Over<f64>,
    /// How long what the client says is held up, in seconds.
    way_back: Over<f64>,
    /// So many bytes get through at once, before it only carries what it carries.
    burst: f64,
}

const GOOD: Link = Link {
    carries: |_| 1_000_000.0,
    round_trip: |_| 0.001,
    uneven: 0.0,
    loses: 0,
    others: |_| 0.0,
    way_back: |_| 0.0,
    burst: 0.0,
};

/// With 40 ms there and back, as all others here.
const FAR: Link = Link {
    round_trip: |_| 0.04,
    ..GOOD
};

/// What is on the screen: how many bytes the next picture takes at least, and how many if it is as good as it gets.
type Screen = Over<Option<(f64, f64)>>;

/// Measured with the film of the comparison: 60 of the smallest pictures are 0.45 Mbit/s, and the best are 29.
const FILM: Screen = |_| Some((940.0, 60_000.0));
/// At first, hardly anything moves.
const QUIET_FILM: Screen = |time| {
    Some(if time < 15.0 {
        (900.0, 1_300.0)
    } else {
        (940.0, 60_000.0)
    })
};
/// Letters and a clock.
const TYPING: Screen = |time| ((time * 60.0) as u32 % 6 == 0).then_some((150.0, 600.0));

/// Text that scrolls can't get much smaller.
const DOCUMENT: Screen = |_| Some((6_000.0, 60_000.0));

struct Case {
    link: Link,
    screen: Screen,
    /// How many seconds the client takes for a picture.
    decodes: Over<f64>,
    /// The encoder makes pictures so many times larger than it was told.
    overshoots: f64,
    /// A whole picture is so many times larger.
    whole: f64,
}

const CASE: Case = Case {
    link: FAR,
    screen: FILM,
    decodes: |_| 0.004,
    overshoots: 1.0,
    whole: 8.0,
};

struct Shown {
    sent: f64,
    at: f64,
    bytes: f64,
    /// From 0 for the worst to 1 for as good as it gets.
    quality: f64,
}

/// What someone saw for some time.
#[derive(Debug)]
struct Seen {
    pictures_per_second: f64,
    /// The longest time without a new picture, in milliseconds.
    gap: f64,
    /// How old nine out of ten pictures were at most, in milliseconds.
    age: f64,
    quality: f64,
    kilobits_per_second: f64,
}

/// The same numbers each time, from 0 to 1.
fn chance(seed: u32) -> f64 {
    let mixed = (seed.wrapping_add(1)).wrapping_mul(2_654_435_761);
    f64::from((mixed ^ (mixed >> 15)).wrapping_mul(2_246_822_519) >> 8) / f64::from(1_u32 << 24)
}

struct OnTheWay {
    sent: f64,
    left: f64,
    bytes: f64,
    quality: f64,
    number: u32,
}

/// Runs it in steps of a millisecond.
fn run(case: &Case, seconds: f64) -> Vec<Shown> {
    const STEP: f64 = 0.001;
    let start = Instant::now();
    let at = |time: f64| start + Duration::from_secs_f64(time);
    let mut sends = Desktop::new(start);
    let link = &case.link;
    let mut router: VecDeque<OnTheWay> = VecDeque::new();
    // When the client says something, when that arrives, and for how long it had the picture.
    let mut says: VecDeque<(f64, f64, f64)> = VecDeque::new();
    let mut shown: Vec<Shown> = Vec::new();
    let (mut allowance, mut client_free, mut last_there, mut last_back) =
        (link.burst, 0.0, 0.0, 0.0);
    let (mut number, mut last_sent, mut frame) = (0, None::<f64>, 0);
    for step in 0..(seconds / STEP) as u32 {
        let time = f64::from(step) * STEP;
        while let Some((there, _, waited)) = says.pop_front_if(|said| said.1 <= time) {
            // Nobody knows by how much the clocks differ.
            let there = Duration::from_secs_f64(there + 5_000.0);
            sends.arrived(there, Duration::from_secs_f64(waited), at(time));
        }
        if time * 60.0 >= f64::from(frame) {
            frame += 1;
            if let Some((least, best)) = (case.screen)(time)
                && let Some(largest) = sends.next(at(time))
            {
                let missed = last_sent.map_or(1.0, |last| ((time - last) * 60.0).max(1.0));
                let whole = if number == 0 { case.whole } else { 1.0 };
                let (least, best) = (least * missed.powf(0.2) * whole, best * whole);
                let bytes = (largest as f64 * case.overshoots).clamp(least, best);
                let quality = (bytes / least).ln() / (best / least).ln();
                // Twice the data for each six steps, and nobody needs it finer than 19.
                let quantizer = (51.0 - 6.0 * (bytes / least).log2()).max(19.0);
                sends.sent(bytes as usize, quantizer, at(time));
                router.push_back(OnTheWay {
                    sent: time,
                    left: bytes,
                    bytes,
                    quality,
                    number,
                });
                (number, last_sent) = (number + 1, Some(time));
            }
        }
        let carries = (link.carries)(time) * 125.0 * STEP;
        allowance = (allowance + carries).min(link.burst);
        let mut room = if link.burst > 0.0 {
            allowance.max(carries)
        } else {
            carries
        };
        while room > 0.0
            && let Some(first) = router.front_mut()
        {
            let now = first.left.min(room);
            first.left -= now;
            room -= now;
            allowance = (allowance - now).max(0.0);
            if first.left > 0.0 {
                break;
            }
            let done = router.pop_front().unwrap();
            let round_trip = (link.round_trip)(time);
            let is_lost = link.loses > 0 && done.number % link.loses == link.loses - 1;
            let there = time
                + round_trip / 2.0
                + (link.others)(time)
                + link.uneven * chance(done.number)
                + if is_lost { round_trip + 0.01 } else { 0.0 };
            // Nothing overtakes what was sent before.
            let there = there.max(last_there);
            last_there = there;
            client_free = f64::max(client_free, there) + (case.decodes)(there);
            last_back = f64::max(
                last_back,
                client_free + round_trip / 2.0 + (link.way_back)(client_free),
            );
            says.push_back((there, last_back, client_free - there));
            shown.push(Shown {
                sent: done.sent,
                at: client_free,
                bytes: done.bytes,
                quality: done.quality,
            });
        }
    }
    shown
}

fn seen(shown: &[Shown], from: f64, to: f64) -> Seen {
    let there: Vec<_> = (shown.iter())
        .filter(|picture| (from..to).contains(&picture.at))
        .collect();
    let count = there.len().max(1) as f64;
    let mut times: Vec<f64> = there.iter().map(|picture| picture.at).collect();
    times.insert(0, from);
    times.push(to);
    let gap = (times.windows(2).map(|two| two[1] - two[0])).fold(0.0, f64::max);
    let mut ages: Vec<f64> = (there.iter())
        .map(|picture| picture.at - picture.sent)
        .collect();
    ages.sort_by(f64::total_cmp);
    Seen {
        pictures_per_second: there.len() as f64 / (to - from),
        gap: gap * 1000.0,
        age: ages
            .get(ages.len() * 9 / 10)
            .map_or(f64::INFINITY, |age| age * 1000.0),
        quality: there.iter().map(|picture| picture.quality).sum::<f64>() / count,
        kilobits_per_second: there.iter().map(|picture| picture.bytes).sum::<f64>()
            / 125.0
            / (to - from),
    }
}

/// What must be true of it.
#[derive(Clone, Copy)]
enum Must {
    /// So many pictures per second at least.
    Move(f64),
    /// No longer without a picture, in milliseconds.
    Pause(f64),
    /// No older, in milliseconds.
    Age(f64),
    /// So many kilobits per second at least, or no more.
    Use(f64),
    Save(f64),
}
use Must::{Age, Move, Pause, Save, Use};

type Checks = &'static [(f64, f64, &'static [Must])];

/// Each with its name, what happens, and what has to be true from one second to another.
#[rustfmt::skip]
fn cases() -> Vec<(&'static str, Case, Checks)> {
    let far = |link: Link| Case { link, ..CASE };
    vec![
        (
            "a good connection has no reason to look worse",
            far(GOOD),
            &[(
                3.0,
                20.0,
                &[Move(59.0), Pause(40.0), Age(15.0), Use(8_000.0)],
            )],
        ),
        (
            "typing is there at once on a slow connection",
            Case {
                screen: TYPING,
                ..far(Link {
                    carries: |_| 1_000.0,
                    ..FAR
                })
            },
            &[(3.0, 20.0, &[Move(9.0), Age(40.0)])],
        ),
        (
            "a somewhat longer way isn't a queue, even if little is sent",
            Case {
                screen: QUIET_FILM,
                ..far(Link {
                    carries: |_| 100_000.0,
                    round_trip: |time| if time < 5.0 { 0.001 } else { 0.05 },
                    ..FAR
                })
            },
            &[
                (5.5, 15.0, &[Move(57.0), Pause(100.0)]),
                (16.0, 30.0, &[Move(59.0), Use(8_000.0)]),
            ],
        ),
        (
            "neither is a longer one",
            Case {
                screen: QUIET_FILM,
                ..far(Link {
                    carries: |_| 100_000.0,
                    round_trip: |time| if time < 5.0 { 0.001 } else { 0.08 },
                    ..FAR
                })
            },
            &[
                (5.5, 15.0, &[Move(57.0), Pause(100.0)]),
                (16.0, 30.0, &[Move(59.0), Use(8_000.0)]),
            ],
        ),
        (
            "nor if a large picture comes right after that",
            Case {
                screen: |time| match time {
                    5.03..5.045 => Some((20_000.0, 42_000.0)),
                    _ => QUIET_FILM(time),
                },
                ..far(Link {
                    carries: |_| 10_000.0,
                    round_trip: |time| if time < 5.0 { 0.001 } else { 0.08 },
                    ..FAR
                })
            },
            &[
                (5.5, 15.0, &[Move(57.0), Pause(100.0)]),
                (18.0, 30.0, &[Move(57.0), Use(6_500.0)]),
            ],
        ),
        (
            "01 it suddenly carries far less",
            far(Link {
                carries: |time| if time < 10.0 { 20_000.0 } else { 2_000.0 },
                ..FAR
            }),
            &[
                (5.0, 10.0, &[Move(59.0), Use(8_000.0)]),
                (10.0, 12.0, &[Pause(400.0)]),
                (
                    12.0,
                    30.0,
                    &[Move(50.0), Pause(150.0), Age(120.0), Use(1_500.0)],
                ),
            ],
        ),
        (
            "02 it carries more again",
            far(Link {
                carries: |time| {
                    if (5.0..15.0).contains(&time) {
                        1_000.0
                    } else {
                        20_000.0
                    }
                },
                ..FAR
            }),
            &[
                (17.0, 19.0, &[Use(3_000.0)]),
                (19.0, 30.0, &[Move(59.0), Use(8_000.0)]),
            ],
        ),
        (
            "03 uneven delay is not a slow connection",
            far(Link {
                carries: |_| 20_000.0,
                uneven: 0.06,
                ..FAR
            }),
            &[(5.0, 30.0, &[Move(57.0), Age(110.0), Use(8_000.0)])],
        ),
        (
            "04 neither are lost packets",
            far(Link {
                carries: |_| 20_000.0,
                loses: 20,
                ..FAR
            }),
            &[(5.0, 30.0, &[Move(57.0), Use(8_000.0)])],
        ),
        (
            "05 after a second without anything, all is as before",
            far(Link {
                carries: |time| {
                    if (10.0..11.0).contains(&time) {
                        0.0
                    } else {
                        20_000.0
                    }
                },
                ..FAR
            }),
            &[
                (5.0, 10.0, &[Use(8_000.0)]),
                (11.2, 13.0, &[Pause(150.0), Use(6_000.0)]),
                (13.0, 20.0, &[Move(59.0), Use(8_000.0)]),
            ],
        ),
        (
            "06 a longer way carries as much",
            far(Link {
                carries: |_| 20_000.0,
                round_trip: |time| if time < 10.0 { 0.02 } else { 0.2 },
                ..FAR
            }),
            &[(13.0, 30.0, &[Move(57.0), Use(8_000.0)])],
        ),
        (
            "07 an upload only holds up what the client says",
            far(Link {
                carries: |_| 20_000.0,
                way_back: |time| {
                    if (10.0..20.0).contains(&time) {
                        0.3
                    } else {
                        0.0
                    }
                },
                ..FAR
            }),
            &[(11.0, 30.0, &[Move(57.0), Use(8_000.0)])],
        ),
        (
            "08 a download of someone else leaves something",
            far(Link {
                carries: |time| {
                    if (10.0..20.0).contains(&time) {
                        10_000.0
                    } else {
                        20_000.0
                    }
                },
                others: |time| {
                    if (10.0..20.0).contains(&time) {
                        0.1
                    } else {
                        0.0
                    }
                },
                ..FAR
            }),
            &[
                (13.0, 20.0, &[Move(55.0), Use(5_000.0)]),
                (23.0, 30.0, &[Move(59.0), Use(8_000.0)]),
            ],
        ),
        (
            "09 what gets through at once at first says too much",
            far(Link {
                carries: |_| 4_000.0,
                burst: 250_000.0,
                ..FAR
            }),
            &[(
                8.0,
                30.0,
                &[Move(55.0), Pause(200.0), Age(150.0), Use(3_000.0)],
            )],
        ),
        (
            "10 it starts on a slow connection",
            far(Link {
                carries: |_| 1_000.0,
                ..FAR
            }),
            &[(
                4.0,
                20.0,
                &[Move(40.0), Pause(200.0), Age(150.0), Use(750.0)],
            )],
        ),
        (
            "11 typing says nothing about the connection",
            Case {
                screen: |time| {
                    if (5.0..25.0).contains(&time) {
                        TYPING(time)
                    } else {
                        FILM(time)
                    }
                },
                ..far(Link {
                    carries: |_| 20_000.0,
                    ..FAR
                })
            },
            &[(25.5, 35.0, &[Move(59.0), Use(8_000.0)])],
        ),
        (
            "12 it got faster while nothing moved",
            Case {
                screen: |time| {
                    if (10.0..20.0).contains(&time) {
                        None
                    } else {
                        FILM(time)
                    }
                },
                ..far(Link {
                    carries: |time| if time < 10.0 { 1_000.0 } else { 20_000.0 },
                    ..FAR
                })
            },
            &[
                (20.1, 22.0, &[Move(55.0), Pause(100.0)]),
                (22.0, 24.0, &[Use(5_000.0)]),
                (24.0, 30.0, &[Use(8_000.0)]),
            ],
        ),
        (
            "13 it doesn't run into the same limit all the time",
            far(Link {
                carries: |_| 5_000.0,
                ..FAR
            }),
            &[(
                10.0,
                60.0,
                &[Move(58.0), Pause(120.0), Age(80.0), Use(4_000.0)],
            )],
        ),
        (
            "14 everything moves at once, on a connection that got slow",
            Case {
                screen: |time| {
                    if (5.0..15.0).contains(&time) {
                        TYPING(time)
                    } else {
                        FILM(time)
                    }
                },
                ..far(Link {
                    carries: |time| if time < 10.0 { 1_000_000.0 } else { 2_000.0 },
                    ..FAR
                })
            },
            &[
                (15.1, 17.0, &[Pause(500.0)]),
                (17.0, 30.0, &[Move(50.0), Age(120.0), Use(1_500.0)]),
            ],
        ),
        (
            "16 a large whole picture holds up the others only once",
            Case {
                whole: 40.0,
                ..far(Link {
                    carries: |_| 2_000.0,
                    ..FAR
                })
            },
            &[(4.0, 20.0, &[Move(50.0), Pause(200.0), Age(120.0)])],
        ),
        (
            "19 the encoder makes more than it was told",
            Case {
                overshoots: 1.5,
                ..far(Link {
                    carries: |_| 5_000.0,
                    ..FAR
                })
            },
            &[(
                6.0,
                30.0,
                &[Move(55.0), Pause(150.0), Age(100.0), Use(3_800.0)],
            )],
        ),
        (
            "21 even the worst pictures don't fit 60 times a second",
            Case {
                // A page of text that scrolls so fast that each picture is a new one.
                screen: |_| Some((8_000.0, 60_000.0)),
                ..far(Link {
                    carries: |_| 1_000.0,
                    ..FAR
                })
            },
            &[(
                5.0,
                30.0,
                &[Move(9.0), Pause(250.0), Age(250.0), Use(800.0)],
            )],
        ),
        (
            "22 the client's computer is slow",
            Case {
                decodes: |_| 0.03,
                ..far(Link {
                    carries: |_| 20_000.0,
                    ..FAR
                })
            },
            &[(5.0, 30.0, &[Move(29.0), Pause(100.0), Age(130.0)])],
        ),
        (
            "23 the client's computer is slow for a while",
            Case {
                decodes: |time| {
                    if (5.0..15.0).contains(&time) {
                        0.03
                    } else {
                        0.004
                    }
                },
                ..far(Link {
                    carries: |_| 20_000.0,
                    ..FAR
                })
            },
            &[
                (8.0, 15.0, &[Move(28.0), Age(130.0)]),
                (19.0, 30.0, &[Move(57.0), Age(60.0)]),
            ],
        ),
        (
            "24 the client says nothing for two seconds",
            far(Link {
                carries: |_| 20_000.0,
                way_back: |time| {
                    if (10.0..12.0).contains(&time) {
                        12.0 - time
                    } else {
                        0.0
                    }
                },
                ..FAR
            }),
            &[(13.0, 20.0, &[Move(59.0), Use(8_000.0)])],
        ),
        (
            "large pictures show that it carries more again",
            Case {
                screen: DOCUMENT,
                ..far(Link {
                    carries: |time| if time < 35.0 { 2_000.0 } else { 11_000.0 },
                    ..FAR
                })
            },
            &[
                (13.0, 35.0, &[Move(15.0), Pause(200.0)]),
                (38.0, 50.0, &[Move(57.0), Pause(100.0)]),
            ],
        ),
        (
            "a much longer way is no queue",
            far(Link {
                carries: |time| match time {
                    ..10.0 => 20_000.0,
                    10.0..15.0 => 2_000.0,
                    _ => 100_000.0,
                },
                round_trip: |time| match time {
                    ..10.0 => 0.04,
                    10.0..15.0 => 0.3,
                    _ => 0.15,
                },
                ..FAR
            }),
            &[
                (12.0, 15.0, &[Move(45.0), Pause(300.0), Use(1_300.0)]),
                (17.0, 20.0, &[Move(57.0), Use(5_000.0)]),
            ],
        ),
        (
            "the way gets far longer from one moment to the next",
            far(Link {
                carries: |_| 100_000.0,
                others: |time| if time < 10.0 { 0.0 } else { 0.3 },
                ..GOOD
            }),
            &[
                (10.0, 11.0, &[Pause(400.0)]),
                (10.4, 12.0, &[Move(50.0), Pause(120.0), Use(5_000.0)]),
                (12.0, 20.0, &[Move(59.0), Use(8_000.0)]),
            ],
        ),
        (
            "a page that scrolls goes on when nearly everything is gone",
            Case {
                screen: |_| Some((8_000.0, 90_000.0)),
                ..far(Link {
                    carries: |time| match time {
                        ..10.0 => 100_000.0,
                        10.0..12.0 => 10_000.0,
                        12.0..17.5 => 1_000.0,
                        _ => 50_000.0,
                    },
                    round_trip: |time| match time {
                        ..5.0 => 0.001,
                        5.0..10.0 => 0.3,
                        10.0..17.5 => 0.04,
                        _ => 0.005,
                    },
                    uneven: 0.03,
                    loses: 50,
                    ..FAR
                })
            },
            &[
                (12.0, 14.0, &[Pause(700.0)]),
                (14.0, 17.5, &[Move(9.0), Pause(300.0)]),
                // Readable pictures of it need 14 Mbit/s for 60 per second, so there are fewer.
                (19.0, 22.0, &[Move(44.0)]),
            ],
        ),
        (
            "it falls a second time right after the first",
            far(Link {
                carries: |time| match time {
                    ..10.0 => 100_000.0,
                    10.0..11.0 => 5_000.0,
                    _ => 500.0,
                },
                round_trip: |_| 0.15,
                ..FAR
            }),
            &[
                (11.0, 13.0, &[Pause(700.0)]),
                (13.0, 20.0, &[Move(20.0), Pause(400.0), Age(400.0)]),
            ],
        ),
        (
            "a film gets no more than it needs",
            far(FAR),
            &[(5.0, 30.0, &[Move(59.0), Save(10_500.0)])],
        ),
    ]
}

/// Says what is wrong with each, and how many are fine.
fn check(only: Option<&str>) -> (usize, Vec<String>) {
    let (mut fine, mut wrong) = (0, Vec::new());
    for (name, case, checks) in cases() {
        if only.is_some_and(|only| !name.starts_with(only)) {
            continue;
        }
        let seconds = checks.iter().map(|check| check.1).fold(0.0, f64::max);
        let shown = run(&case, seconds + 1.0);
        let mut is_fine = true;
        for (from, to, musts) in checks {
            let seen = seen(&shown, *from, *to);
            let fails: Vec<String> = (musts.iter())
                .filter_map(|must| {
                    let (what, is, should, holds) = match *must {
                        Move(least) => (
                            "per second",
                            seen.pictures_per_second,
                            least,
                            seen.pictures_per_second >= least,
                        ),
                        Pause(most) => ("ms without a picture", seen.gap, most, seen.gap <= most),
                        Age(most) => ("ms old", seen.age, most, seen.age <= most),
                        Use(least) => (
                            "kbit/s used",
                            seen.kilobits_per_second,
                            least,
                            seen.kilobits_per_second >= least,
                        ),
                        Save(most) => (
                            "kbit/s at most",
                            seen.kilobits_per_second,
                            most,
                            seen.kilobits_per_second <= most,
                        ),
                    };
                    (!holds).then(|| format!("{is:.0} {what}, not {should:.0}"))
                })
                .collect();
            println!(
                "{} {name}, {from}-{to} s: {:.0} per second, longest gap {:.0} ms, {:.0} ms old, quality {:.2}, {:.0} kbit/s",
                if fails.is_empty() { "    " } else { "FAIL" },
                seen.pictures_per_second,
                seen.gap,
                seen.age,
                seen.quality,
                seen.kilobits_per_second
            );
            if !fails.is_empty() {
                is_fine = false;
                wrong.push(format!("{name}, {from}-{to} s: {}", fails.join("; ")));
            }
        }
        fine += usize::from(is_fine);
    }
    (fine, wrong)
}

/// How `encoding` and `viewers` use all of this.
struct Desktop {
    rate: Rate,
    share: Share,
    pace: Pace,
    number: u64,
    confirmed: u64,
}

impl Desktop {
    fn new(now: Instant) -> Self {
        Self {
            rate: Rate::new(now),
            share: Share::new(now),
            pace: Pace::new(now),
            number: 0,
            confirmed: 0,
        }
    }

    /// How many bytes the next picture may have. None if there should be none now.
    fn next(&mut self, now: Instant) -> Option<usize> {
        self.rate.prepare(FULL_HD, now);
        if !self.pace.is_ready(now) || !self.rate.is_ready(now) {
            self.share.missed(now);
            return None;
        }
        let (video, still) = (self.rate.for_next(), self.rate.for_still());
        self.share.next(video, self.rate.most(), still, now)
    }

    fn sent(&mut self, bytes: usize, quantizer: f64, now: Instant) {
        self.number += 1;
        self.pace.sent(now);
        self.rate.sent(self.number, bytes, now);
        let video = self.rate.kilobits_per_second();
        self.share.sent(bytes, Some(quantizer as u8), video, now);
    }

    /// The client has the oldest picture that is on its way since `at` by its own clock, and decoded it after it
    /// had `waited` there.
    fn arrived(&mut self, at: Duration, waited: Duration, now: Instant) {
        self.confirmed += 1;
        self.pace.arrived(waited, now);
        self.rate.arrived(self.confirmed, Some(at), waited, now);
    }
}

#[test]
fn people_see_what_they_should_on_every_connection() {
    let (fine, wrong) = check(std::env::var("CASE").ok().as_deref());
    assert!(
        wrong.is_empty(),
        "{fine} are fine, but:\n{}",
        wrong.join("\n")
    );
}
