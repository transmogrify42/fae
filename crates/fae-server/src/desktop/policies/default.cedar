// What Fae allows unless /etc/fae/policy.cedar says something else.

// Everyone who can sign in on a shared server.
@id("start")
permit (principal, action == Fae::Action::"start", resource);

// People for their own desktops, and everyone whom the owner has allowed or given a link.
@id("join")
permit (principal, action == Fae::Action::"join", resource);

// Those to whom the owner gave it.
@id("control")
permit (principal, action == Fae::Action::"control", resource)
when { context.role != "watching" };

@id("clipboard-for-owners")
permit (
  principal,
  action in [Fae::Action::"clipboardCopyOut", Fae::Action::"clipboardPasteIn"],
  resource
)
when { context.role == "owner" };

// Everyone has their own, and nobody sees that of someone else.
@id("clipboard-history")
permit (principal, action == Fae::Action::"keepClipboardHistory", resource);

// The owner's files. In control, someone could still open them in the desktop.
@id("files-for-owners")
permit (
  principal,
  action in [Fae::Action::"fileUpload", Fae::Action::"fileDownload"],
  resource
)
when { context.role == "owner" };

// Everyone who is connected can show the others something.
@id("draw")
permit (principal, action == Fae::Action::"draw", resource);

// People who watch together also listen together.
@id("listen")
permit (principal, action == Fae::Action::"listen", resource);

// The desktop's apps hear them as if they were the owner.
@id("speak")
permit (principal, action == Fae::Action::"speak", resource)
when { context.role == "owner" };

// The apps are the owner's.
@id("film")
permit (principal, action == Fae::Action::"film", resource)
when { context.role == "owner" };

// The apps are the owner's here too.
@id("identify")
permit (principal, action == Fae::Action::"identify", resource)
when { context.role == "owner" };

@id("connect-device")
permit (principal, action == Fae::Action::"connectDevice", resource)
when { context.role == "owner" };

// The programs are the owner's here too.
@id("use-channel")
permit (principal, action == Fae::Action::"useChannel", resource)
when { context.role == "owner" };

// It takes documents out of the desktop, like files.
@id("print")
permit (principal, action == Fae::Action::"print", resource)
when { context.role == "owner" };

@id("chat")
permit (principal, action == Fae::Action::"chat", resource);

@id("whiteboard")
permit (principal, action == Fae::Action::"whiteboard", resource);

// Everyone who is connected can talk with the others.
@id("call")
permit (
  principal,
  action in [Fae::Action::"joinCall", Fae::Action::"showCamera"],
  resource
);

// Agents work with the owner's account. So someone also needs control for this, because in control
// they could do the same in a terminal.
@id("ask-agent")
permit (principal, action == Fae::Action::"askAgent", resource)
when { context.role != "watching" };

// Nobody has to use a client that blocks it. Files without something like this only let in clients
// that can, and browsers can't.
@id("capture-screen")
permit (principal, action == Fae::Action::"captureScreen", resource);

// Everyone sees when a desktop is recorded.
@id("recordings-for-owners")
permit (
  principal,
  action in [Fae::Action::"record", Fae::Action::"watchRecordings"],
  resource
)
when { context.role == "owner" };

// Without their name over the picture, and without a pattern in it that they don't see.
@id("skip-watermarks")
permit (
  principal,
  action in [Fae::Action::"skipWatermark", Fae::Action::"skipHiddenWatermark"],
  resource
);
