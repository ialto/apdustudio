# The store listing

ApduStudio for Android's page on Google Play, in English (United States), the store's default
language. The folder follows fastlane's layout (`metadata/android/<language>/`): the Android listing
workflow checks it with Google Play, or sends it, with the `listing` lane of `Fastfile`
(`../RELEASING.md`, "The listing").

| File | Console field | Limit | Now |
|---|---|---|---|
| `title.txt` | App name | 30 characters | 10 |
| `short_description.txt` | Short description | 80 characters | 72 |
| `full_description.txt` | Full description | 4,000 characters | about 2,200 |
| `changelogs/<versionCode>.txt` | Release notes of that build | 500 characters | |
| `images/icon.png` | App icon | 512 × 512, 32-bit PNG | |
| `images/featureGraphic.png` | Feature graphic | 1024 × 500, PNG or JPEG, no alpha | |
| `images/phoneScreenshots/` | Phone screenshots | 2 to 8, PNG or JPEG, no alpha, the long side at most twice the short one | |

The images are drawn by the app's own tests, from its demo states and their made-up values
(`StoreImagesTest`):

```sh
./gradlew --no-daemon :app:testDebugUnitTest --tests '*StoreImagesTest*'
```

They land in `app/build/store/images/`, laid out as `images/` here: look at them, then copy them
here. A release's notes go in `changelogs/` under its versionCode (`../RELEASING.md` says how a tag
gives it); the Android release workflow sends them with the build.

The texts are written for people who work with smart cards: what the app does, in plain English, with no
claim the code doesn't keep. A change to what the app does or collects changes the full
description with it, and the privacy policy (`../../docs/privacy.md`).
