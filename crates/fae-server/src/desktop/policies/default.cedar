// What Fae allows unless /etc/fae/policy.cedar says something else.

// Everyone who has a link or the password.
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
