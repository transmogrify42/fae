@0xcf2b4cfa1ff0a4de;
# What the server and its clients say to each other.
#
# Both sides send a stream of these messages, in order, over any connection that keeps
# the order: QUIC, TLS, SSH or a local socket. Each message is in Cap'n Proto's standard
# stream format and in one piece, so its data can be used without copying it.
#
# To change this without breaking older programs, only add to the end. A program ignores
# messages that it doesn't know.

struct ToServer {
  union {
    hello @0 :Hello;           # Always first.
    key @1 :Key;
    pointer @2 :Point;
    button @3 :Button;
    # While a key or button is down, the client repeats that message several times a second.
    # When it stops, the server lets go, so that a lost connection doesn't leave it down.
    scroll @4 :Scroll;
    received @5 :UInt64;       # Only from old clients, which now say `arrived`.
    startOver @6 :Void;        # The client can't decode, and needs a whole picture.
    resize @7 :Extent;         # Pictures show whether and when the desktop does it.
    passwordProof @8 :Data;    # OPAQUE's last message.
    layout @9 :Text;
    # The keyboard's layout, whenever it changes, and once at the start if the client knows
    # it. These are parts of XKB's symbols with a plus between them: "de(nodeadkeys)", or
    # "us+ctrl(nocaps)". The desktop keeps its layout if it doesn't know this one.
    keymap @10 :Text;
    # The same as XKB's complete text format, from a client that doesn't know the name.
    layoutInKeymap @11 :UInt8; # Which of the layouts in that is on, from zero.
    lessData @12 :Bool;
    # Whether to leave out everything in pictures but `data`. Someone else who watches the
    # same desktop still gets it.
    limit @13 :UInt32;
    # The most that pictures may take, in kilobits per second. Zero for no limit.
    characters @14 :List(Character);
    # What keys type, from a client that can't find out the layout but sees this when they are
    # pressed. The desktop changes its layout there if it types something else.
    areYouThere @15 :Void;
    # From a client that has heard nothing for a while, and can't see that the connection still
    # works in another way.
    text @16 :Text;
    # What someone has written without a key for each character, for example with an input
    # method. The desktop types it.
    setAccess @17 :Change;     # Only the desktop's owner can do this.
    remove @18 :UInt64;
    # Ends the connection of the person with this number. Only for the owner too.
    askForPeople @19 :Void;
    # Instead of hello, from the owner's own programs on the same computer. The answer is
    # `people`, also to `setAccess` and `remove`, and then the connection ends.
    offerText @20 :Void;       # Not used any more. `copied` has taken its place.
    paste @21 :Text;           # The same.
    clipboard @22 :Text;       # The same.
    signIn @23 :SignIn;
    # Always first with a shared server. Someone signs in there, picks a desktop, and then
    # says hello to that desktop over the same connection.
    answer @24 :Text;          # To `question`.
    openDesktop @25 :UInt32;   # The display number of one from `signedIn`.
    startDesktop @26 :NewDesktop;
    comesFrom @27 :Text;
    # The IP address of the person, before hello. Only from programs on the desktop's own
    # computer, which pass a connection on.
    certificates @28 :List(Data);
    # Between the two parts of a shared server, after `comesFrom`: the certificate whose key
    # the person has, and those that vouch for it.
    askForControl @29 :Void;   # The owner sees that this person asks, in the list of people.
    draw @30 :Line;            # Over the desktop, for everyone else. The person is always this one.
    clearDrawings @31 :Void;   # This person's own, or everyone's if the desktop's owner asks.
    undoDrawing @32 :Void;     # This person's last one.
    light @33 :Light;
    pointAs @34 :Look;         # How the others see this person's pointer from now on.
    fitEveryone @35 :Bool;
    # Whether the desktop may only be as large as `Fit` says. Only the owner decides this.
    managedDevice @36 :Void;
    # Only from a shared server, before `comesFrom`: the person's computer is managed.
    samlForm @37 :Data;
    # Between the two parts of a shared server, after `comesFrom`: what a browser has brought
    # from the organization's SAML provider. The answer is `signInAt`, for that browser.
    askForQuality @38 :Void;   # The answer is `quality`.
    say @39 :Message;          # In the chat, for everyone who may use it.
    react @40 :Reaction;       # To a message in the chat.
    unsay @41 :UInt64;         # Deletes the message with this number. The owner can delete any.
    typing @42 :Void;          # This person is writing in the chat. Sent again while that goes on.
    stopAnswer @43 :UInt64;    # Of an agent, in the message with this number.
    decide @44 :Decision;      # Answers what an agent asks in its message.
    erase @45 :Mark;           # A drawing over the desktop: this person's own, or any for the owner.
    onBoard @46 :OnBoard;
    files @47 :FilesWanted;
    listen @48 :Bool;          # Whether this person wants to hear the desktop. Not until they say so.
    speak @49 :Sound;          # What this person's microphone hears, while `wantMicrophone` names an app.
    copied @50 :Clipboard;     # On this person's computer.
    film @51 :Filmed;          # What this person's camera sees, while `wantCamera` names an app.
    finger @52 :Finger;        # It comes again several times a second while it touches, like keys.
    stylus @53 :Stylus;        # The same, also while it is near.
    gamepad @54 :Gamepad;
    # So does this while anything on it is pressed.
    cardReaders @55 :List(CardReader);
    # All of this person's, again after each change, once `wantCards` is true.
    cardAnswer @56 :CardAnswer;
    securityKeys @57 :List(SecurityKey);
    # All that this person has plugged in, again after each change, once `wantKeys` is true.
    keyAnswer @58 :KeyAnswer;
    devices @59 :List(Device);
    # All that this person connects to the desktop, again after each change, once `mayConnect` is
    # true.
    serial @60 :Serial;
    usb @61 :Usb;
    mouse3d @62 :Mouse3d;
    # This comes again several times a second too, while it isn't in its middle or a button is down.
    arrange @63 :List(Monitor);
    # Instead of `resize`, from someone who wants the desktop on several monitors: where each is in
    # the picture.
    closeApp @64 :Void;
    # Someone has closed the window where they see an app. The app may ask something before it ends.
    makeCode @65 :Text;
    # The owner wants to go on with another device. This is where this one has reached the desktop,
    # such as `fae://server:8032`, or empty if that was in another way than over the network.
    openDesktopOn @66 :Spot;   # Like `openDesktop`, to a gateway.
    ask @67 :Text;
    # Between the two parts of a shared server, instead of `signIn`: what an administrator wants
    # to know or do, as JSON.
    announce @68 :Text;
    # Instead of hello, from the owner's own programs: a message for everyone who is connected.
    unused69 @69 :Data;
    unused70 @70 :Data;
    record @71 :Bool;          # Starts or ends the recording of the desktop.
    remember @72 :UInt32;
    # How many minutes of its past the desktop keeps from now on. Zero stops that, and
    # what there is stays until it is too old.
    recordings @73 :RecordingsWanted;
    arrived @74 :Arrived;
    channels @75 :List(Text);  # The names of those for which this person's client has a program.
    channel @76 :Channel;
    # Also the first message from a program on the desktop's own computer, instead of hello, with `open`.
    decodesAv1 @77 :Bool;
    # Whether this client can decode AV1 with a color for each pixel, from now on. A desktop may then use
    # that if the client asks for less data.
    call @78 :InCall;          # Joins the call, changes something about it, or leaves it.
    talk @79 :Sound;           # What this person's microphone hears, for the call.
    showFace @80 :Filmed;      # What this person's camera sees, for the call.
    screenRate @81 :UInt16;
    # How many pictures per second this person's screen can show, whenever that changes. The desktop
    # may then draw as many. Clients that don't say it have 60.
    passwordStart @82 :Data;   # OPAQUE's first message, after `askPassword`.
    signature @83 :Data;       # The answer to `sign`, in the form of `ssh-keygen -Y sign`.
    identified @84 :Text;
    # Only from the service, before `comesFrom`: whom it has signed in, as JSON. Without it, it is
    # the desktop's owner.
    clippings @85 :Clippings;  # Nothing about the clipboard history comes before `start`.
    video @86 :VideoRate;      # How much video may take for this person, from now on.
  }
}

struct Arrived {
  picture @0 :UInt64;        # The number of the last one that was decoded.
  waited @1 :UInt32;
  # In microseconds, from when all of it was there until it was decoded. The connection isn't to blame
  # for this time.
  there @2 :UInt64;
  # In microseconds, when all of it was there, by a clock of the client that only goes forward. It shows whether
  # pictures come further apart than they were sent. Zero if the client doesn't say.
}

struct ToClient {
  union {
    welcome @0 :Welcome;       # The answer to hello.
    refused @1 :Text;          # Why, for a person to read. The connection ends.
    picture @2 :Picture;
    cursor @3 :Cursor;
    ended @4 :Text;            # The desktop has ended, and why.
    passwordAnswer @5 :Data;   # OPAQUE's second message, for `passwordStart`.
    here @6 :Void;             # The answer to areYouThere.
    people @7 :List(Person);
    # Everyone who is connected, at the start and whenever that changes.
    clipboard @8 :Text;        # Not used any more. `copied` has taken its place.
    wantClipboard @9 :Void;    # The same.
    blocked @10 :Text;         # Something this person tried isn't allowed, and why.
    question @11 :Question;    # Something that signing in needs. There can be several.
    signedIn @12 :SignedIn;
    banner @13 :Text;
    # What the administrator wants people to read before they sign in, in Markdown. The managed
    # service's page for browsers already has it.
    openedDesktop @14 :UInt32; # The answer to `openDesktop` and `startDesktop`, unless refused.
    signInAt @15 :Text;
    # The provider's page, for the person's browser. What comes back from there goes into a new
    # `signIn`, over another connection.
    shown @16 :Shown;
    fit @17 :Fit;              # Only for the owner.
    blockCapture @18 :Bool;
    # Whether other programs may not capture the window. Comes before the first picture, and
    # whenever it changes.
    quality @19 :Quality;
    mayChat @20 :Bool;         # At the start if this person may, and whenever it changes.
    said @21 :List(Said);
    # What someone has written in the chat, or what was written before this person came. The same
    # number again means that the message has changed.
    typing @22 :List(UInt64);  # The others who are writing in the chat, whenever that changes.
    mayUseBoard @23 :Bool;     # The whiteboard. False until this comes, and then `board` follows.
    board @24 :Shown;          # What is new on it. There is no light.
    files @25 :FilesTold;
    mayListen @26 :Bool;       # To the desktop's sound. False until this comes.
    sound @27 :Sound;
    wantMicrophone @28 :Text;  # The app that records now. Empty if none does, or this person may not speak.
    copied @29 :Clipboard;     # In the desktop.
    wantCamera @30 :WantedCamera;
    filmed @31 :UInt64;        # The number of the `film` that has just arrived.
    shake @32 :Shake;
    wantCards @33 :Bool;       # Whether apps look for smart cards, and this person may offer theirs.
    cardCall @34 :CardCall;    # Each gets one answer, and those for one card come one after the other.
    wantKeys @35 :Bool;        # Whether this person may offer their security keys.
    keyCall @36 :KeyCall;
    mayConnect @37 :Bool;      # Whether this person may connect devices to the desktop.
    serial @38 :Serial;
    usb @39 :Usb;
    monitors @40 :List(Monitor);
    # Where the desktop's monitors are in its picture, whenever that changes, and at the start if
    # there are several.
    app @41 :App;
    # Only from a desktop that shows one app and nothing else, at the start and whenever this changes.
    code @42 :Code;            # The answer to `makeCode`.
    openedDesktopOn @43 :Spot; # Like `openedDesktop`, from a gateway.
    notes @44 :List(Note);
    # Between the two parts of a gateway, before `signedIn`: what lets the person in on each server.
    report @45 :Text;          # The answer to `ask`, as JSON, and to a note with an administrator's order.
    announcement @46 :Text;    # From the administrator. It stays until the person has read it.
    waiting @47 :Text;         # Why a new desktop takes longer than usual.
    unused48 @48 :Data;
    unused49 @49 :Data;
    recording @50 :Recording;  # At the start, and whenever it changes.
    recordings @51 :RecordingsTold;
    channel @52 :Channel;
    mayCall @53 :MayCall;      # False for both until this comes.
    callers @54 :List(Caller); # Everyone in the call. Empty if there is none. It comes whenever this changes.
    voices @55 :Sound;         # Of the others in the call, already mixed, only for those who are in it.
    face @56 :Face;
    faceArrived @57 :UInt64;   # The number of the `showFace` that has just arrived. The next can follow.
    wantFace @58 :Void;        # Someone needs the next `showFace` to be whole.
    askPassword @59 :Void;
    # The person's password, which only `passwordStart` and `passwordProof` say something about. So
    # the client also finds out whether this is the right server.
    sign @60 :Sign;
    goTo @61 :UInt16;          # Sign in at this port instead, on the same computer.
    clippings @62 :Clippings;
    problem @63 :Problem;      # Only for the owner, at the start and whenever it changes.
  }
}

struct Problem {
  # With the computer that the desktop is on, and what someone can do about it.
  title @0 :Text;              # Empty once it is over.
  text @1 :Text;
  command @2 :Text;            # For a terminal there.
}

struct Sign {
  key @0 :Data;                # One of those in `signIn`.
  challenge @1 :Data;
  # The client signs this after the SHA-256 hash of the certificate that it sees, for the namespace
  # `fae`. So nobody in between can use the signature.
}

struct Spot {
  server @0 :Text;             # What the gateway calls it.
  display @1 :UInt32;
}

struct Note {
  server @0 :Text;             # What the gateway calls it.
  note @1 :Data;               # For `signIn`.
}

struct Code {
  link @0 :Text;               # For a browser. Empty if the network can't reach the desktop.
  squares @1 :Data;
  # The same link as a QR code, row by row from the top left, with one byte for each square. Zero is
  # light. It is as wide as it is high, and has no margin.
}

struct App {
  title @0 :Text;              # Of its main window. Empty while it has none.
  icon @1 :Data;               # A PNG file. Empty if it has none, or if it is still the same.
  isFullScreen @2 :Bool;       # Whether the app wants to fill the screen.
  width @3 :UInt16;
  height @4 :UInt16;
  # How large the app would like the desktop to be. Zero if it doesn't ask for anything now.
}

struct Monitor {
  x @0 :UInt16;
  y @1 :UInt16;
  width @2 :UInt16;
  height @3 :UInt16;
}

struct Hello {
  version @0 :UInt16;
  secret @1 :Data;             # From a link, or a token. Empty where the connection proves who it is.
  password @2 :Data;           # Not used any more, like `plainPassword`. `passwordStart` has taken its place.
  wantsDirect @3 :Bool;        # Asks for the way over the network, from a client that uses SSH.
  plainPassword @4 :Text;
  blocksCapture @5 :Bool;
  # Whether this client can keep other programs from capturing its window. Only its word for it.
  passed @6 :Data;             # From an earlier `welcome`, after the connection was lost for a moment.
}

struct Welcome {
  version @0 :UInt16;
  title @1 :Text;
  width @2 :UInt16;
  height @3 :UInt16;
  token @4 :Data;              # The secret for coming back, if the client needs one.
  port @5 :UInt16;             # Where to come back, if the client asked. Zero for nowhere.
  certificate @6 :Data;        # The SHA-256 hash of the certificate there.
  sizeStays @7 :Bool;          # Nobody connected can change how large the desktop is.
  cards @8 :Data;
  # The addresses of the computer's network cards with six bytes each, for waking it up later. Only
  # for the owner.
  passed @9 :Data;
  # For `hello` when the connection is lost for a moment, so that nobody has to enter the desktop's
  # password again. Empty if it has none.
}

struct SignIn {
  version @0 :UInt16;
  account @1 :Text;            # On the server. It asks if this is empty.
  token @2 :Data;              # From an earlier `signedIn`, instead of an account and questions.
  returnTo @3 :Text;
  # The service's own page, where the organization's provider can send the person's browser after
  # they have signed in there. Someone who gives an account does that only if passwords aren't allowed.
  response @4 :Text;           # What the provider added to that address after the question mark.
  usesCertificate @5 :Bool;    # They are who their certificate for this connection says.
  ticket @6 :Data;             # From Kerberos, for the service `HTTP` on the server.
  clientPort @7 :UInt16;
  # Where Fae's own client waits for the browser, on the person's computer. The page there sends it
  # on after asking them. Zero for browsers.
  note @8 :Data;               # From a gateway that the server trusts, which has signed them in.
  keys @9 :Data;
  # The public SSH keys that the client can sign with, one after another as SSH writes them, each with
  # its length in four bytes before it.
  provesPassword @10 :Bool;    # Whether the client understands `askPassword`.
}

struct Question {
  text @0 :Text;               # For a person to read. It can have several lines.
  isSecret @1 :Bool;           # Whether to hide the answer while it is typed.
}

struct SignedIn {
  token @0 :Data;              # For coming back without signing in, for a while.
  desktops @1 :List(Desktop);  # This person's own.
  missing @2 :List(Text);
  # The servers that a gateway can't reach now. The person could have desktops there too.
  load @3 :Load;               # Only for gateways.
  pools @4 :List(Text);        # The kinds of desktops that they can start. Empty if there is only one.
}

struct Load {
  used @0 :Float32;
  # How much of its processors, memory or GPU a server uses, whichever is most. One is all.
  desktops @1 :UInt16;         # How many are open, also of others.
  processors @2 :UInt16;
  isResting @3 :Bool;          # An administrator wants no new desktops there.
}

struct Desktop {
  display @0 :UInt32;
  name @1 :Text;               # Empty if it has none.
  program @2 :Text;            # What it runs, such as `Xfce Session`.
  server @3 :Text;             # Where it is, if a gateway says it.
}

struct NewDesktop {
  size @0 :Extent;
  name @1 :Text;               # Empty for none.
  elsewhere @2 :UInt16;        # How many desktops this person has on other servers. From a gateway.
  pool @3 :Text;               # One of `SignedIn.pools`. Empty if there are none.
}

enum Access {
  watching @0;                 # The desktop ignores this person's mouse, keyboard and size.
  control @1;
  owner @2;                    # The same, and decides about the others.
}

struct Person {
  number @0 :UInt64;           # A connection's own. It is never used again for another.
  name @1 :Text;               # From the desktop's owner, never from the person.
  access @2 :Access;
  isYou @3 :Bool;
  asksForControl @4 :Bool;
  picture @5 :Data;            # Of the person, as a small square JPEG. Empty if there is none.
  isAgent @6 :Bool;            # A program that people can talk to in the chat.
}

struct Change {
  person @0 :UInt64;
  access @1 :Access;
}

struct Key {
  code @0 :UInt16;             # Which key on the keyboard, as Linux numbers them.
  down @1 :Bool;
}

struct Character {
  code @0 :UInt16;             # Which key, as in `Key`.
  level @1 :UInt8;             # 1 with Shift, 2 with AltGr, 3 with both, 0 with neither.
  character @2 :UInt32;
  # In Unicode. A combining one stands for a dead key, which adds it to the next character.
  # Zero says that this key is AltGr itself.
}

struct Point {                 # In pixels from the top left of the desktop.
  x @0 :Int32;
  y @1 :Int32;
}

struct Button {
  code @0 :UInt16;             # As Linux numbers them: 0x110 is left, 0x111 right.
  down @1 :Bool;
}

struct Scroll {                # 120 is one step of a mouse wheel. Right and down are positive.
  x @0 :Int32;
  y @1 :Int32;
}

struct Extent {                # In pixels.
  width @0 :UInt16;
  height @1 :UInt16;
  percent @2 :UInt16;          # Only in `resize`: how large things should be. 200 for a screen with
                               # twice as many pixels. Zero if the client doesn't say.
}

struct Picture {
  number @0 :UInt64;
  whole @1 :Bool;              # Whether it can be decoded without the ones before it.
  width @2 :UInt16;
  height @3 :UInt16;
  data @4 :Data;               # H.264 in Annex B format, BT.709 with limited range.
  color @5 :Data;
  # Most decoders only know 4:2:0, where four pixels share one color. This is a second video
  # of the same size, with what each of the four has of its own. An empty one stays as it
  # was, but a whole picture without this has none until the next.
  #
  # With a and b for the color of the upper two pixels and c and d for the lower two, `data`
  # has their average. This has 128 plus a quarter of
  #   across   = a - b + c - d
  #   down     = a + b - c - d
  #   diagonal = a - b - c + d
  # Its Y has four parts, each half as wide and half as high: on the left those for U, on
  # the right those for V, above `across` and below `down`. Its U and V have `diagonal`.

  coarse @6 :Data;
  # Where `color` is out of date, so that four pixels share one color until it is sent again.
  # Counts blocks of 16 by 16 pixels in rows from the top, those at the edges too: one byte
  # for how many are up to date, the next for how many are not, and so on. More than 255 are
  # 255, 0 and the rest. After the last byte, all are up to date.

  strips @7 :List(Strip);
  # The original pixels of blocks that are still. They cover the video there.
  exact @8 :Data;
  # Which blocks have that now, counted in the same way: first how many don't. In all others,
  # the video counts again.
  format @9 :Format;           # Of `data`. It changes only with a whole picture.
}

enum Format {
  h264 @0;
  av1 @1;
  # Only for those who can decode it. It has a color for each pixel (4:4:4), so it needs no `color`. Each
  # picture is one temporal unit in the low-overhead format.
}

struct Strip {
  row @0 :UInt16;              # Of blocks, from the top.
  blocks @1 :Data;             # Which ones in this row, counted in the same way.
  pixels @2 :Data;
  # The pixels of these blocks side by side, with a byte each for red, green and blue. What each pixel adds to the one on its left (all colors are 0 before the first one of a
  # line) makes three planes, one after the other: blue, green minus blue, and green minus red.
  # Numbers that don't fit into a byte start over. Together they are one Zstandard frame.
}

struct Cursor {
  width @0 :UInt16;            # Zero hides it.
  height @1 :UInt16;
  hotspotX @2 :UInt16;
  hotspotY @3 :UInt16;
  pixels @4 :Data;             # RGBA rows from the top. Color is multiplied by alpha.
}

struct Shown {
  # What the others show, whenever it changes. In this order.
  cleared @0 :List(UInt64);    # Whose drawings are gone. Zero for everyone's.
  lines @1 :List(Line);
  pointers @2 :List(Pointer);
  undone @3 :List(UInt64);     # Whose last drawing is gone. This counts after `cleared`.
  light @4 :Light;             # Only if it has changed.
  erased @5 :List(Mark);       # This counts before `lines` too.
}

struct Fit {
  # The largest desktop that nobody has to shrink. All zero if nobody else is there.
  width @0 :UInt16;
  height @1 :UInt16;
  isOn @2 :Bool;               # When this changes, clients send `resize` again.
}

struct Quality {
  # How this person gets the picture at the moment.
  kilobitsPerSecond @0 :UInt32; # The most that the video takes now.
  limit @1 :Limit;
  onGpu @2 :Bool;              # Whether a GPU encodes it.
  missed @3 :UInt32;           # Pictures of the desktop that this person didn't get, since the last answer.
  processor @4 :Float32 = -1;  # How busy the desktop's computer is. One is all of it, and less than zero unknown.
  graphics @5 :Float32 = -1;   # The same for its GPUs.
}

enum Limit {
  # What keeps the picture from being better.
  nothing @0;
  connection @1;
  person @2;                   # What they said with `limit`.
}

struct Message {
  text @0 :Text;               # Can have some Markdown. It is never HTML.
  replyTo @1 :UInt64;          # The number of the message that this answers. Zero for none.
  changes @2 :UInt64;          # The number of this person's message that this replaces. Zero for none.
  image @3 :Data;              # A PNG, JPEG or WebP file. Empty if there is none.
}

struct Reaction {
  message @0 :UInt64;
  emoji @1 :Text;
  isOn @2 :Bool;
}

struct Said {
  number @0 :UInt64;           # Later ones are higher.
  person @1 :UInt64;           # They may be gone.
  name @2 :Text;
  text @3 :Text;
  time @4 :UInt64;             # In seconds since 1970.
  isYou @5 :Bool;
  replyTo @6 :UInt64;
  hasChanged @7 :Bool;
  isGone @8 :Bool;             # Deleted. The rest is empty.
  reactions @9 :List(Reactions);
  image @10 :Data;
  hasImage @11 :Bool;          # If `image` is empty, the client has it already, or it is too old.
  answer @12 :Answer;          # Not there if a person wrote it.
}

struct Decision {
  message @0 :UInt64;
  choice @1 :Text;             # The `id` of one of the choices.
}

struct Answer {
  # From an agent. The message changes while it works.
  state @0 :State;
  steps @1 :List(Step);        # What it has done, or is doing.
  permission @2 :Permission;   # Not there if it doesn't ask for one now.
  mayDecide @3 :Bool;          # Whether this person can stop it and answer the question.

  enum State {
    working @0;
    done @1;
    failed @2;
    stopped @3;
  }
}

struct Step {
  title @0 :Text;
  state @1 :Answer.State;
}

struct Permission {
  # What the agent wants to do. Someone has to allow it first.
  title @0 :Text;
  detail @1 :Text;             # Such as the whole command. Only for those who may decide.
  choices @2 :List(Choice);
}

struct Choice {
  id @0 :Text;
  name @1 :Text;
  isYes @2 :Bool;
}

struct Reactions {
  # Everyone who reacted to a message in the same way.
  emoji @0 :Text;
  names @1 :List(Text);
  isYours @2 :Bool;            # Whether this person is one of them.
}

struct Light {
  # Everything but a circle is darker, to show others where to look. There is one at most.
  person @0 :UInt64;           # The desktop fills this in.
  place @1 :Point;
  radius @2 :UInt16;           # In pixels of the desktop. Zero is for no light.
}

enum Tool {
  pen @0;
  marker @1;                   # Wide, and what is below shows through.
  arrow @2;                    # From the first point to the last. Those between don't count.
  rectangle @3;                # The same.
  oval @4;                     # The same.
  text @5;                     # Its first point is the top left of what is written.
}

enum Look {
  name @0;                     # Only the name, with a corner that points.
  arrow @1;
  dot @2;
}

struct Line {
  person @0 :UInt64;
  starts @1 :Bool;             # Otherwise this continues the person's last one.
  points @2 :List(Point);
  tool @3 :Tool;               # Counts where it starts.
  number @4 :UInt32;
  # Which one of this person's it is. They choose it, and never use one again. A part that
  # continues a line has the same.
  text @5 :Text;               # Only for that tool, and only where it starts.
  size @6 :UInt16;             # How high a line of the text is, in pixels like the points.
}

struct Mark {
  # One drawing.
  person @0 :UInt64;
  number @1 :UInt32;
}

struct OnBoard {
  # The whiteboard is a white page that everyone shares, 1920 pixels wide and 1080 high. What is
  # on it stays when whoever drew it leaves. The apps in the desktop never see it.
  union {
    draw @0 :Line;
    erase @1 :Mark;            # Anyone's.
    undo @2 :Void;             # This person's last one.
    clear @3 :Void;            # This person's own, or everything if the desktop's owner asks.
    point @4 :Point;
  }
}

struct Pointer {
  person @0 :UInt64;
  place @1 :Point;
  look @2 :Look;
}

struct FilesWanted {
  # Files go in parts, in both directions, and several can be on their way at once. The client
  # chooses a number for each and never uses one again.
  union {
    list @0 :Text;             # A folder on the desktop's computer. Empty for the home folder.
    send @1 :File;
    # To the desktop. The path is that of a folder, or empty for the one for downloads. The parts
    # follow without waiting for an answer.
    part @2 :FilePart;
    get @3 :File;
    # From the desktop. To go on after a pause or on a new connection, `from` is how much has
    # arrived, and `size` and `changed` are what `opened` said. Else none of them count.
    received @4 :FileProgress;
    stop @5 :UInt64;           # Either direction.
    getPrinted @6 :File;
    # The same as `get`, for what `printed` said. Its path is only to find it again.
    makeFolder @7 :File;
    # In the folder with this path, or in the one for downloads if that is empty. The answer is
    # `done`, with the name that it has there, or `stopped`. The size doesn't count.
    pause @8 :UInt64;
    # The desktop keeps what has arrived of this file, as it also does if the connection is lost.
    # To go on, send it again with the same key. To pause a file from the desktop, stop it.
    forget @9 :Data;
    # The key of a file that nobody wants to go on with.
    getVideo @10 :VideoOf;
    # The same as `get`, for a part of a recording as MP4. The desktop makes it first, and says with
    # `making` how far it is. Only for those whose `mayUse` says so.
  }
}

struct VideoOf {
  file @0 :File;               # Its path is the recording's `id`, and `opened` has its name again.
  since @1 :UInt32;            # Both in milliseconds since the recording started.
  until @2 :UInt32;
}

struct FilesTold {
  union {
    mayUse @0 :MayUseFiles;    # At the start if this person may, and whenever it changes.
    folder @1 :Folder;
    opened @2 :File;
    # The answer to `get`, and the parts follow. Also to `send` if that has a key and is again, and
    # then the client sends its parts after this. They start at `from`, which is zero if the file
    # has changed or nothing of it is there.
    part @3 :FilePart;
    received @4 :FileProgress;
    done @5 :File;
    # A whole file has arrived in the desktop, or a folder is there. The path is that of the folder
    # that it is in, and the name is the one it has there.
    stopped @6 :FileStopped;
    printed @7 :File;          # This person has printed something, as PDF. There is no number.
    making @8 :FileMaking;     # Before `opened`, while the desktop makes the file.
  }
}

struct FileMaking {
  number @0 :UInt64;
  percent @1 :UInt8;           # How much of it is done.
}

struct File {
  number @0 :UInt64;
  path @1 :Text;
  name @2 :Text;
  size @3 :UInt64;
  isAgain @4 :Bool;
  # The connection was lost before the answer. So this may be there already, and there is no second
  # one if that is the same file, or an empty folder. Also after a pause.
  changed @5 :UInt64;
  # Another number whenever the file has changed, for whoever has it. Zero if that isn't known, and
  # then it always starts over.
  from @6 :UInt64;             # How much of it is there already.
  key @7 :Data;
  # For files to the desktop: 16 random bytes that nobody else knows, or empty. Only the same person
  # can go on with a file.
}

struct FilePart {
  number @0 :UInt64;
  data @1 :Data;               # At most 32 KiB.
}

struct FileProgress {
  # How much has arrived. Whoever sends doesn't have more on the way than the connection can carry
  # without delay, so that the rest stays quick.
  number @0 :UInt64;
  bytes @1 :UInt64;
}

struct FileStopped {
  number @0 :UInt64;
  reason @1 :Text;             # For a person to read.
}

struct MayUseFiles {
  send @0 :Bool;
  get @1 :Bool;
  makeFolders @2 :Bool;        # Older desktops don't know `makeFolder`, and never answer it.
  pause @3 :Bool;              # Older desktops always start over, and don't know `pause`.
  videos @4 :Bool;             # Whether they can get recordings as videos.
}

struct Folder {
  path @0 :Text;               # The whole one, without links.
  problem @1 :Text;            # Why it can't be shown, for a person to read. Else empty.
  entries @2 :List(Entry);

  struct Entry {
    name @0 :Text;
    isFolder @1 :Bool;
    size @2 :UInt64;
    changed @3 :UInt64;        # In seconds since 1970.
  }
}

struct WantedCamera {
  app @0 :Text;                # The one that films now. Empty if none does, or this person may not.
  width @1 :UInt16;            # The size that suits the app. Others work too.
  height @2 :UInt16;
}

# Names, codes and numbers for smart cards are those of PC/SC on Linux.

struct CardReader {
  name @0 :Text;
  state @1 :UInt32;            # What is so has a low bit. Above 16 bits is the number of changes.
  about @2 :Data;              # What the card says about itself first, its ATR. Empty without one.
}

struct CardCall {
  card @0 :UInt32;             # The desktop chooses it with `connect`, and it counts until `disconnect`.
  union {
    connect :group {
      reader @1 :Text;
      app @2 :Text;            # The one that wants to use it.
      sharing @3 :UInt32;
      protocols @4 :UInt32;
    }
    reconnect :group {
      sharing @5 :UInt32;
      protocols @6 :UInt32;
      start @7 :UInt32;
    }
    disconnect @8 :UInt32;     # What to do with it.
    begin @9 :Void;            # Nobody else uses it until `end`.
    end @10 :UInt32;           # What to do with it.
    status @11 :Void;
    transmit :group {
      protocol @12 :UInt32;
      data @13 :Data;
    }
    control :group {
      code @14 :UInt32;
      data @15 :Data;
    }
    attribute @16 :UInt32;
    setAttribute :group {
      attribute @17 :UInt32;
      data @18 :Data;
    }
  }
}

struct CardAnswer {
  card @0 :UInt32;
  result @1 :UInt32;           # Zero if it worked.
  protocol @2 :UInt32;         # For `connect`, `reconnect` and `transmit`.
  data @3 :Data;
}

# Commands and errors for security keys are those of CTAPHID, without its packets and channels.

struct SecurityKey {
  number @0 :UInt8;            # It stays the same while the key is plugged in.
  abilities @1 :UInt8;         # What it can do, from its answer to INIT.
}

struct KeyCall {
  session @0 :UInt32;          # One that an app has with a key. It starts with the first command.
  union {
    command :group {           # It gets one answer, before the next.
      key @1 :UInt8;
      app @2 :Text;            # The one that wants to use it.
      code @3 :UInt8;
      data @4 :Data;
    }
    cancel @5 :Void;           # The command, if there is one. It still gets its answer.
    end @6 :Void;              # Also ends the command. There is no answer.
  }
}

struct KeyAnswer {
  session @0 :UInt32;
  code @1 :UInt8;              # That of the command, or the one for an error.
  data @2 :Data;
}

struct Device {
  # One of the person's own computer, which programs in the desktop can use like their own.
  number @0 :UInt8;            # It stays the same while the device is connected.
  name @1 :Text;
  vendor @2 :UInt16;           # The numbers from USB, or zero.
  product @3 :UInt16;
  union {
    serialPort @4 :Void;
    usb @5 :UsbDevice;         # Programs talk to it themselves.
  }
}

struct UsbDevice {
  descriptors @0 :Data;        # That of the device, and then those of all its configurations.
  configuration @1 :UInt8;     # The one that it is in, or zero.
  speed @2 :UInt32;            # In kilobits per second.
  manufacturer @3 :Text;
  serialNumber @4 :Text;
}

struct Usb {
  # Between a program in the desktop and a USB device. Whoever sends doesn't have more on the way than
  # the connection can carry without delay, so that the rest stays quick.
  device @0 :UInt8;
  request @1 :UInt32;          # The desktop chooses it, and `done` has the same. Zero for `received`.
  union {
    transfer @2 :UsbTransfer;  # These go to the client, which answers all but `cancel` with `done`.
    cancel @3 :Void;
    claim @4 :UInt8;           # The number of an interface.
    release @5 :UInt8;
    choose @6 :UsbSetting;
    configure @7 :UInt8;
    clear @8 :UInt8;           # The endpoint has stopped, and should go on.
    reset @9 :Void;
    done @10 :UsbResult;       # To the desktop.
    data @11 :Data;
    # At most 32 KiB of a transfer: after `transfer` if it goes to the device, else before `done`.
    received @12 :UInt64;
    # In both directions: how much has arrived for this device in all. Each of the others counts as the
    # bytes in its `data`, and one more.
  }
}

struct UsbTransfer {
  endpoint @0 :UInt8;          # As in the descriptors, or zero for control.
  length @1 :UInt32;
  setup @2 :Data;              # Eight bytes, only for control.
}

struct UsbSetting {
  interface @0 :UInt8;
  setting @1 :UInt8;
}

struct UsbResult {
  status @0 :UsbStatus;
  length @1 :UInt32;           # How much of the transfer the device has taken or given.
}

enum UsbStatus {
  done @0;
  cancelled @1;
  stalled @2;                  # The device doesn't want this.
  gone @3;
  failed @4;
  busy @5;                     # Another program has it.
}

struct Serial {
  # What happens at a serial port. The person's client does it in this order.
  device @0 :UInt8;
  union {
    open @1 :SerialSettings;   # To the client, also when the settings change. `lines` is the answer.
    close @2 :Void;            # To the client. To the desktop, it says that this can't be opened.
    data @3 :Data;             # In both directions.
    taken @4 :UInt32;          # To the desktop: how many bytes the port has sent since the last time.
    lines @5 :UInt8;
    # Those that are on. To the client: DTR and RTS, from the lowest bit, and a break. To the desktop:
    # CTS, DSR, RI and CD.
  }
}

struct Channel {
  # Connects a program in the desktop with one on a person's own computer.
  number @0 :UInt32;           # The desktop chooses it.
  union {
    open @1 :Text;             # To the client: starts its program for the channel with this name.
    close @2 :Void;            # This side sends no more. The client's program can still answer.
    data @3 :Data;             # At most 16 KiB.
    taken @4 :UInt32;
    # How much of the other side's data its program has taken since the last time. Each `data` counts as
    # its bytes and 1024 more. No side has more than 4 MiB on the way.
    gone @5 :Void;             # The other side's program has ended, or nobody could start it.
  }
}

struct SerialSettings {
  speed @0 :UInt32;            # In bits per second.
  bits @1 :UInt8;              # In each character, from 5 to 8.
  stopBits @2 :UInt8;          # 1 or 2.
  parity @3 :Parity;
  flow @4 :FlowControl;
}

enum Parity {
  none @0;
  odd @1;
  even @2;
}

enum FlowControl {
  none @0;
  software @1;                 # With the characters XON and XOFF.
  hardware @2;                 # With RTS and CTS.
}

struct Gamepad {
  # One of this person's gamepads, all of it each time.
  number @0 :UInt8;            # It stays the same while they have it.
  isThere @1 :Bool;            # If not, it is gone, and the rest means nothing.
  buttons @2 :UInt32;
  # A bit for each, in the order of the web's "standard gamepad", from the lowest: the right four, down,
  # right, left and up; the bumpers, the triggers, back and start, the two sticks; the cross, up,
  # down, left and right; and the one in the middle.
  leftX @3 :Int16;             # To the right.
  leftY @4 :Int16;             # Down.
  rightX @5 :Int16;
  rightY @6 :Int16;
  leftTrigger @7 :UInt8;       # How far they are pressed.
  rightTrigger @8 :UInt8;
}

struct Mouse3d {
  # This person's 3D mouse, such as a SpaceMouse, all of it each time.
  vendor @0 :UInt16;           # From USB, or zero.
  product @1 :UInt16;
  x @2 :Int16;                 # How far it is pushed to the right, up, and away from the person.
  y @3 :Int16;
  z @4 :Int16;
  turnX @5 :Int16;             # How far it is turned around each of them.
  turnY @6 :Int16;
  turnZ @7 :Int16;
  buttons @8 :UInt32;          # A bit for each.
}

struct Shake {
  # A game wants to shake one of this person's gamepads. Each of these takes the place of the last.
  number @0 :UInt8;
  slow @1 :UInt16;             # How strong the motor with slow vibrations is.
  fast @2 :UInt16;
  millis @3 :UInt16;
}

struct Finger {
  number @0 :UInt8;            # From 0 to 31. It stays the same until the finger is up.
  x @1 :Int32;                 # In 256ths of a pixel in the desktop.
  y @2 :Int32;
  isDown @3 :Bool;
}

struct Stylus {
  # A pen, all of it each time.
  x @0 :Int32;                 # In 256ths of a pixel in the desktop.
  y @1 :Int32;
  pressure @2 :UInt16;         # All bits are the most.
  tiltX @3 :Int8;              # In degrees from upright, to the right.
  tiltY @4 :Int8;              # And towards the person.
  rotation @5 :UInt16;         # Around itself, in degrees clockwise.
  isNear @6 :Bool;             # If not, it is gone, and the rest means nothing.
  isDown @7 :Bool;
  isEraser @8 :Bool;           # This is the other end.
  buttons @9 :UInt8;
  # The lowest bit is the one that opens menus, like the right mouse button. The next is like the
  # middle one.
}

struct Filmed {
  number @0 :UInt64;           # One more than the last.
  isWhole @1 :Bool;            # It doesn't need the one before. The first one is, and some later.
  data @2 :Data;               # H.264 with start codes, in 4:2:0.
}

struct Sound {
  # 10 ms in stereo at 48 kHz, as one Opus packet.
  number @0 :UInt64;
  # One more than the last, also for those that aren't sent because nothing can be heard in them.
  packet @1 :Data;
}

struct Clipboard {
  # Either side says when something was copied there. The other one asks for what it wants of that,
  # and gets it part by part. The desktop only asks once something there pastes.
  union {
    offer @0 :Offer;
    want @1 :Want;
    part @2 :Part;
  }

  struct Offer {
    number @0 :UInt64;         # Of this copy. What was offered before is gone.
    kinds @1 :List(CopiedKind);
  }

  struct Want {
    number @0 :UInt64;
    kind @1 :CopiedKind;
    start @2 :UInt64;          # Up to 32 KiB from there.
  }

  struct Part {
    number @0 :UInt64;
    kind @1 :CopiedKind;
    start @2 :UInt64;
    size @3 :UInt64;           # Of all of it. Zero if it is gone.
    data @4 :Data;
  }
}

enum CopiedKind {
  text @0;
  richText @1;                 # HTML.
  image @2;                    # PNG.
}

struct Recording {
  # Whether the desktop is recorded now. Everyone sees that.
  by @0 :Text;                 # Who started it. Empty if nobody has.
  started @1 :UInt64;          # In seconds since 1970.
  remembers @2 :UInt32;        # How many minutes of its past the desktop keeps. Zero for none.
  mayRecord @3 :Bool;          # What this person may do.
  mayWatch @4 :Bool;
  mostRemembered @5 :UInt32;   # What `remember` can ask for, in minutes.
}

struct RecordingsWanted {
  union {
    list @0 :Void;
    open @1 :Text;             # The recording with this id. Again to see how far it is now.
    piece @2 :WantedPiece;
    delete @3 :Text;           # The answer is `list`.
    search @4 :Search;         # The answer is `found`.
    apps @5 :WantedPiece;      # Those in front since this piece.
    ask @6 :AboutRecording;    # The answer is `answer`, again and again while it grows.
    stopAsking @7 :Void;       # Whatever was asked doesn't matter any more.
  }
}

struct AboutRecording {
  # A question for an agent, about a part of a recording. Nobody else gets to know what it says.
  # Without a recording, it is about all of them. Then `since` and `until` don't matter, `clock` is
  # what this person's clock says now, like 2026-12-26T09:12:00+01:00, and times in the answer have
  # the recording in front, like [1766736720-0a1b2c3d/1:02:09].
  number @0 :UInt32;           # The client chooses it.
  agent @1 :Text;
  recording @2 :Text;
  since @3 :UInt32;            # In milliseconds since the recording started.
  until @4 :UInt32;            # The same.
  clock @5 :Text;              # What this person's clock said when it started.
  text @6 :Text;
}

struct Search {
  recording @0 :Text;          # Empty for all of them.
  words @1 :Text;              # They have to be together in a line, in any order.
  app @2 :Text;                # Only while this one is in front. Empty for all of them.
  kind @3 :Text;               # The same for all apps that are for this, as in `Stretch`.
}

struct WantedPiece {
  recording @0 :Text;
  number @1 :UInt32;
}

struct RecordingsTold {
  union {
    list @0 :List(Recorded);   # Oldest first.
    opened @1 :Opened;
    piece @2 :Piece;
    problem @3 :Problem;
    found @4 :Found;
    apps @5 :Apps;
    answer @6 :Answer;
  }

  struct Answer {
    number @0 :UInt32;         # Of the question.
    text @1 :Text;             # All of it until now, in Markdown. Times are like [1:02:09].
    isDone @2 :Bool;
    problem @3 :Text;          # Why there is no answer, or empty.
  }

  struct Found {
    words @0 :Text;            # What this answers.
    moments @1 :List(Moment);  # Latest first in each recording. There can be more.
  }

  struct Moment {
    recording @0 :Text;
    at @1 :UInt32;             # In milliseconds since the recording started.
    app @2 :Text;
    title @3 :Text;            # Of the app's window.
    text @4 :Text;             # The line with the words. Empty if they are in one of the others.
    place @5 :Place;           # Of that line.
  }

  struct Place {
    # In pixels of the desktop then.
    x @0 :UInt16;
    y @1 :UInt16;
    width @2 :UInt16;
    height @3 :UInt16;
  }

  struct Apps {
    recording @0 :Text;
    since @1 :UInt32;          # The number of the first piece that this is about.
    stretches @2 :List(Stretch);  # In order. Each goes on until the next one.
    icons @3 :List(AppIcon);
    busy @4 :List(Busy);       # In order. In between, nobody did anything.
  }

  struct Stretch {
    at @0 :UInt32;             # In milliseconds since the recording started.
    app @1 :Text;              # Empty if none was in front.
    title @2 :Text;
    kind @3 :Text;             # What the app is for, in a word or two. Empty if it doesn't say.
  }

  struct Busy {
    # How much people did in a few seconds, with keys, a mouse or fingers. Not what they did.
    since @0 :UInt32;          # In milliseconds since the recording started.
    until @1 :UInt32;          # The same.
    percent @2 :UInt8;         # In how many of these seconds they did something.
  }

  struct AppIcon {
    app @0 :Text;
    picture @1 :Data;          # A PNG file.
  }

  struct Opened {
    recording @0 :Recorded;
    pieces @1 :List(Start);    # In order.
  }

  struct Start {
    number @0 :UInt32;
    at @1 :UInt32;             # In milliseconds since the recording started.
  }

  struct Piece {
    # Each can be played without the others. A large one comes in several parts.
    recording @0 :Text;
    number @1 :UInt32;
    isLast @2 :Bool;           # The last part of this piece.
    data @3 :Data;
    # Messages as they were on the way to the clients: `picture`, `cursor`, `sound`, `shown` and
    # `people`. Before each are two numbers with four bytes, the lowest first: when it came in
    # milliseconds since the recording started, and how many bytes it has. The first message is a
    # whole picture.
  }

  struct Problem {
    recording @0 :Text;
    reason @1 :Text;
  }
}

struct Recorded {
  id @0 :Text;
  title @1 :Text;              # Of the desktop.
  by @2 :Text;
  started @3 :UInt64;          # In seconds since 1970.
  milliseconds @4 :UInt32;     # How long it is.
  bytes @5 :UInt64;
  isOn @6 :Bool;               # It still goes on.
  isMemory @7 :Bool;           # It is what a desktop remembers of its past.
}

struct InCall {
  isIn @0 :Bool;
  isMuted @1 :Bool;            # Then nothing from this person's microphone is sent.
  hasCamera @2 :Bool;
}

struct MayCall {
  joins @0 :Bool;
  showsCamera @1 :Bool;
}

struct Caller {
  person @0 :UInt64;           # As in `Person`.
  isMuted @1 :Bool;
  hasCamera @2 :Bool;
  isTalking @3 :Bool;          # Something can be heard from them now.
}

struct Face {
  # What the camera of someone in the call sees.
  person @0 :UInt64;
  picture @1 :Filmed;
}

struct Clippings {
  # Something about the clipboard history of the person who is connected. `clippings.rs` in
  # `fae-protocol` has all of them.
  about @0 :Text;              # As JSON.
  data @1 :Data;               # What belongs to it, such as a card. It may be encrypted.
}

struct VideoRate {
  # In kilobits per second. Zero leaves it to the desktop, which looks at the size of the picture. Still pictures
  # don't count.
  ideal @0 :UInt32;            # What it takes if the connection carries that.
  most @1 :UInt32;             # What it may take for a moment, when much changes.
}
