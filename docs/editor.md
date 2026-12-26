# Make a button on a tablet

Start the [secured hub](pairing.md). Sign in, choose **Deck editor** or
open `/?admin&editor`. An administrator can also pair an editing browser:
enable **Allow editing** and leave both profile and button restrictions
empty. The editor reads and replaces the whole deck. Only administrators
can authorize network sources or manage devices.

1. Select **Add page**, enter `main` and choose **Create page**. Set a
   title and the number of columns and rows.
2. Select **Add button** and create `desk`. Set **Button label** to
   `Desk light` and choose the `lamp` glyph. Add **Button notes** for
   anything you want to keep when YAML is regenerated.
3. **Add step** uses the Studio `mock` connector on a fresh hub. Select
   **Toggle Studio control** and choose `lamp` for **Key**. A synchronized
   PC also contributes its supported actions and parameter forms. New
   shell and input commands still require local PC approval.
4. Under **Active when**, choose **Add condition**. Select `mock.lamp`,
   equality and `true`. **Available when** controls whether a press is
   allowed. Conditions can be combined or negated. Only a definite true
   matches.
5. Tap an empty square to place the selected button. Alternatively drag it
   from the library. You can place one button on several pages. **Preview**
   shows the draft without running actions; **Edit** returns to the form.
6. Choose **Plan changes**, check the before/after values and asset
   hashes, enter `Add desk light` and choose **Apply changes**.
7. **Test saved button** executes the saved actions. For this example,
   watch **Desk lamp** change in another Studio tab. Navigation steps
   require a live deck. **Undo** creates a new revision; it does not
   reverse a PC or Studio action.

## Files and recovery

The secured hub initializes a local Git repository at `--config-dir`
(`spil.d` by default). Each button, page and profile has its own file.
`contexts.yaml` and `machines.yaml` contain lists, and `app-aliases.yaml`
maps canonical app names to alternate names. For editor completion, keep
the repository's [schemas](../schemas) beside `spil.d/`. The editor and
CLI write stable YAML, including schema headers. Use `notes` in place
of comments you need to preserve.

The watcher accepts valid local edits automatically, including JSON and
`.yml` files. It leaves the original filenames and formatting alone until
the next editor or CLI apply. If the editor reports an invalid change,
correct the named file on the hub and choose **Reload**. The last good
revision stays active. Stop the hub first when using the [CLI review
workflow](config-cli.md) or making several dependent edits.

Changes to a draft, working files, source bytes or the current revision
can invalidate a review. Reload and review again. A Git operation in
progress or staged changes must be resolved locally first. See
`git -C spil.d log --oneline` for history. Git includes authored media
and vendored hashes. Keep credentials and the hub databases outside the
repository. For unresolved URLs, use [Asset sources](asset-admin.md)
before applying; planning never fetches a remote file.
