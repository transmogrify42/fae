use super::*;
use fae_protocol::Message;

fn member(person: &str, groups: &[&str]) -> Member {
    Member {
        person: person.into(),
        groups: groups.iter().map(|&group| group.into()).collect(),
    }
}

#[test]
fn a_room_is_for_its_people_and_groups_or_everyone() {
    let settings: Settings = toml::from_str(
        r#"
        [[rooms]]
        name = "Everyone"

        [[rooms]]
        name = "Animation"
        groups = ["animators"]
        people = ["bo"]
        "#,
    )
    .unwrap();
    let rooms = |who: Member| {
        settings
            .rooms
            .iter()
            .filter(|room| room.is_for(&who))
            .count()
    };
    assert_eq!(rooms(member("ana", &["animators", "staff"])), 2);
    assert_eq!(rooms(member("bo", &[])), 2);
    assert_eq!(rooms(member("cy", &["bo"])), 1);
}

/// Someone in the rooms, without a network.
struct Guest<'a> {
    visit: Visit<'a>,
    said: mpsc::Receiver<Vec<u8>>,
    _say: mpsc::Sender<Vec<u8>>,
    pace: Pace,
}

impl<'a> Guest<'a> {
    fn new(rooms: &'a Rooms, person: &str) -> Self {
        let (say, said) = mpsc::channel(BEHIND);
        Self {
            visit: rooms.enter(&["Team".into()], &super::author(person), &say),
            said,
            _say: say,
            pace: Pace::default(),
        }
    }

    fn tell(&mut self, message: &ToServer) {
        let message = Received::read(&message.to_bytes()).unwrap();
        self.visit.hear("Team", &message, &mut self.pace);
    }

    fn say(&mut self, text: &str) {
        self.tell(&ToServer::Say(Message {
            text,
            ..Message::default()
        }));
    }

    /// What has come since the last time.
    fn read(&mut self) -> Vec<String> {
        let mut texts = Vec::new();
        while let Ok(message) = self.said.try_recv() {
            let outer = Received::read(&message).unwrap();
            let Ok(Some(ToClient::InRoom(InRoom { room, message }))) = outer.to_client() else {
                panic!("it is about a room");
            };
            assert_eq!(room, "Team");
            match Received::read(message).unwrap().to_client() {
                Ok(Some(ToClient::Said(all))) => texts.extend(all.iter().map(|said| {
                    let who = if said.is_you { "you" } else { &said.name };
                    let reactions = said.reactions.iter().map(|one| one.emoji.as_ref());
                    let more: String = reactions.collect();
                    if said.is_gone {
                        "gone".to_owned()
                    } else {
                        format!("{who}: {}{more} {}", said.text, said.image.len())
                    }
                })),
                Ok(Some(ToClient::People(people))) => {
                    let names: Vec<_> = people.iter().map(|one| one.name.as_ref()).collect();
                    texts.push(names.join("+"));
                }
                Ok(Some(ToClient::Typing(people))) => texts.push(format!("{} type", people.len())),
                Ok(Some(ToClient::Blocked(_))) => texts.push("blocked".into()),
                _ => panic!("that doesn't belong there"),
            }
        }
        texts
    }
}

#[test]
fn a_room_keeps_what_people_wrote() {
    let folder = std::env::temp_dir().join(format!("fae-rooms-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    let rooms = Rooms::kept_in(folder.clone());
    let mut ana = Guest::new(&rooms, "ana");
    let mut bo = Guest::new(&rooms, "bo");
    // On a second desktop.
    let again = Guest::new(&rooms, "bo");
    assert_eq!(ana.read(), ["ana", "ana+bo", "ana+bo"]);
    bo.read();
    ana.tell(&ToServer::Typing);
    assert_eq!(bo.read(), ["1 type"]);
    ana.say("one");
    ana.say("two");
    ana.tell(&ToServer::Say(Message {
        image: b"\xff\xd8\xff",
        ..Message::default()
    }));
    assert_eq!(bo.read(), ["ana: one 0", "0 type", "ana: two 0", "ana:  3"]);
    let emoji = "\u{1f44d}";
    bo.tell(&ToServer::React {
        message: 1,
        emoji,
        is_on: true,
    });
    // Only the person who wrote it can delete it.
    bo.tell(&ToServer::Unsay(2));
    assert_eq!(bo.read(), ["ana: one\u{1f44d} 0"]);
    ana.tell(&ToServer::Unsay(2));
    ana.tell(&ToServer::Say(Message {
        text: "three",
        changes: 1,
        ..Message::default()
    }));
    assert_eq!(bo.read(), ["gone", "ana: three\u{1f44d} 0"]);
    drop((ana, bo, again));

    // After a restart, and after half a line.
    let mut file = OpenOptions::new()
        .append(true)
        .open(folder.join("Team/messages.jsonl"))
        .unwrap();
    file.write_all(b"{\"numb").unwrap();
    let rooms = Rooms::kept_in(folder.clone());
    let mut ana = Guest::new(&rooms, "ana");
    let mut bo = Guest::new(&rooms, "bo");
    let first = ["you: three\u{1f44d} 0", "you:  3", "ana", "ana+bo"];
    assert_eq!(ana.read(), first);
    bo.read();
    ana.say("four");
    assert_eq!(bo.read(), ["ana: four 0"]);
    ana.tell(&ToServer::Unsay(3));
    drop((ana, bo));
    let rooms = Rooms::kept_in(folder.clone());
    let mut bo = Guest::new(&rooms, "bo");
    assert_eq!(bo.read(), ["ana: three\u{1f44d} 0", "ana: four 0", "bo"]);
    let files = fs::read_dir(folder.join("Team")).unwrap().count();
    assert_eq!(files, 1);
    fs::remove_dir_all(folder).unwrap();
}
