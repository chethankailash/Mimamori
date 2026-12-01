# Translations

User-visible strings in Rust use `gettextrs::gettext`. The domain is `mimamori`.

Regenerate the template:

```sh
xgettext --from-code=UTF-8 --keyword=gettext --language=C -o po/mimamori.pot \
  $(grep -v '^#' po/POTFILES.in | grep '\.rs$')
```

Then merge in the data files with `xgettext --join-existing` (desktop, metainfo, gschema, policy). A translation
platform such as Weblate will manage `.po` files once SRS decision D-07 is made.
