# Messaging sites

One file per messaging site the app can send to, `<id>.toml`, compiled in
(`cs_server::messaging_sites`). Only sites a voice message was actually sent
on with a real account ship here; descriptors never tried are kept in
`untested/`, which is not loaded (a user may copy one under the data root,
at their own risk). A service named that no descriptor describes is refused
in the user's language, never replaced by another site. A user's file with the same id under
`<data root>/messaging-sites/<id>.toml` replaces it, and a new id adds a
site; a file that does not parse or check is ignored with one log line. The folder is listed in Artifacts
(`messaging-sites`) once it exists.

```toml
id = "example"                 # lower case, letters, digits and dashes
name = "Example Chat"          # as the site calls itself, shown
hosts = ["chat.example.org"]   # the page's host when it is this site
open = "https://chat.example.org/"   # where it is opened (https)
said = ["example chat"]        # how its name is said, any language
[said_in]                      # optional, per language code
ja = ["エグザンプル"]

[send]                         # the forms a send takes, per content kind
audio = ["voice_message", "document"]   # the first is offered first
other = ["document"]           # anything that is not audio
```

Send forms are generic gestures in code, never a site's own: a
`voice_message` is recorded through the page's own recorder with the
app's virtual microphone; a `document` is attached as a file (dropped on
the composer, pasted, or set on the page's file input, then the preview's
send pressed). When a kind has more than one form and the user did not say
which ("as a document", "as a voice message"), it is asked once, in the
descriptor's order; the confirmation then has the one button of the form
chosen. A document goes as it is (64 MB at most).
