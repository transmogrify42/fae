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
    received @5 :UInt64;       # The number of the last picture that arrived.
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
  }
}

struct ToClient {
  union {
    welcome @0 :Welcome;       # The answer to hello.
    refused @1 :Text;          # Why, for a person to read. The connection ends.
    picture @2 :Picture;
    cursor @3 :Cursor;
    ended @4 :Text;            # The desktop has ended, and why.
    passwordAnswer @5 :Data;   # OPAQUE's second message, if hello had the first one.
  }
}

struct Hello {
  version @0 :UInt16;
  secret @1 :Data;             # From a link, or a token. Empty where the connection proves who it is.
  password @2 :Data;           # Someone with a password sends OPAQUE's first message instead.
  wantsDirect @3 :Bool;        # Asks for the way over the network, from a client that uses SSH.
}

struct Welcome {
  version @0 :UInt16;
  title @1 :Text;
  width @2 :UInt16;
  height @3 :UInt16;
  token @4 :Data;              # The secret for coming back, if the client needs one.
  port @5 :UInt16;             # Where to come back, if the client asked. Zero for nowhere.
  certificate @6 :Data;        # The SHA-256 hash of the certificate there.
}

struct Key {
  code @0 :UInt16;             # Which key on the keyboard, as Linux numbers them.
  down @1 :Bool;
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
}

struct Picture {
  number @0 :UInt64;
  whole @1 :Bool;              # Whether it can be decoded without the ones before it.
  width @2 :UInt16;
  height @3 :UInt16;
  data @4 :Data;               # H.264 in Annex B format, BT.709 with limited range.
}

struct Cursor {
  width @0 :UInt16;            # Zero hides it.
  height @1 :UInt16;
  hotspotX @2 :UInt16;
  hotspotY @3 :UInt16;
  pixels @4 :Data;             # RGBA rows from the top. Color is multiplied by alpha.
}
