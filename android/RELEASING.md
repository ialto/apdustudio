# Releasing ApduStudio for Android

ApduStudio for Android ships on Google Play only. Each release is an App Bundle signed with the
upload key; Google re-signs what it delivers with the app signing key it holds (Play App
Signing). A tag builds the bundle, signs it once a person has approved, and sends it to Google
Play's internal test; the store listing goes with fastlane, from a workflow of its own. Production
is always a person's to publish, in the Play Console. No key to Google Play is kept in GitHub or
in the repository. No GitHub release is made for the app: the repository's latest release, which
the site offers for download, stays the desktop's.

## Versions and tags

The app has its own versions and tags, apart from the desktop's (`vX.Y.Z`, which start the
desktop's Release workflow and nothing of the app's):

| Tag | Build | versionName | versionCode |
|---|---|---|---|
| `android-vX.Y.Z-beta.N` | a test build, N from 1 to 98 | `X.Y.Z-beta.N` | `X*1000000 + Y*10000 + Z*100 + N` |
| `android-vX.Y.Z` | the release | `X.Y.Z` | `X*1000000 + Y*10000 + Z*100 + 99` |

So `android-v1.0.0-beta.1` is versionCode 1000001 and `android-v1.0.0` is 1000099: each beta
comes before its release, and every build after the one before it, as Google Play requires.
`.github/scripts/android-version.py` computes them, and runs its examples with no argument.
A build from Android Studio or `./gradlew` without a tag is version 0.1.0, code 1.

Test builds go to the internal and closed tests; releases go to the open test, then to production.

## The first release

ApduStudio 1.5.0 is the first desktop release that links phones, so the app's first release goes
with it, in this order:

1. **On a phone, before Play.** A release build (R8 on), signed with the debug key Android's tools
   make on each machine, is installed by hand and tried with the PC's release candidate. Built
   unsigned, it is signed by the SDK's `apksigner`, from its newest `build-tools` folder, with the
   values Android gives every debug key. `<sdk>` is the Android SDK's folder (`sdk.dir` in
   `local.properties`, where backslashes are doubled, or `ANDROID_HOME`), and `apksigner` needs the
   JDK's `java` in the `PATH` or `JAVA_HOME`. The build ends with `checkReleaseLogs`, which stops it
   if the release still writes to Android's log. On Linux or macOS, from `android/`:

   ```sh
   ./gradlew --no-daemon :app:assembleRelease
   <sdk>/build-tools/<newest>/apksigner sign --ks "$HOME/.android/debug.keystore" \
     --ks-pass pass:android --ks-key-alias androiddebugkey --key-pass pass:android \
     --out app/build/outputs/apk/release/app-release-debug-key.apk \
     app/build/outputs/apk/release/app-release-unsigned.apk
   ```

   In Windows PowerShell, where the tool is `apksigner.bat`:

   ```powershell
   .\gradlew.bat --no-daemon :app:assembleRelease
   & "<sdk>\build-tools\<newest>\apksigner.bat" sign --ks "$env:USERPROFILE\.android\debug.keystore" --ks-pass pass:android --ks-key-alias androiddebugkey --key-pass pass:android --out app\build\outputs\apk\release\app-release-debug-key.apk app\build\outputs\apk\release\app-release-unsigned.apk
   ```

   The APK, `app-release-debug-key.apk`, has the release's id,
   `com.ialto.apdustudio`: uninstall it before installing the app from Google Play, which refuses
   to update an app signed with another key. The debug build (`com.ialto.apdustudio.dev`) can
   stay.
2. **Internal test.** Before `main` goes to GitHub, the date at the head of `docs/privacy.md`
   becomes the day it goes online. Once `main` is on GitHub, the workflow run by hand (Actions,
   Android release, Run workflow) rehearses the build on Linux, without the key. Then the tag
   `android-v1.0.0-beta.1` builds the bundle, which goes to Google Play's internal test, with the
   privacy policy's address on GitHub until the site has it. This first bundle is uploaded in the
   console by hand: Google Play takes an app's first build no other way. The app installed from
   Play and the PC's release candidate are tried together, while a fault of the phone link can
   still be fixed on both sides.
3. **ApduStudio 1.5.0**, then the site, which publishes the privacy policy at `/privacy/`.
4. **Open test.** The privacy policy's address and the data safety form in the console, the
   listing, then the tag `android-v1.0.0`, whose bundle goes to the open test, sent to Google for
   review: anyone can then join the test and install the app from Google Play.
5. **Production.** The same bundle, promoted from the open test once people have used it.

## Once

### The upload key

The upload key is made and kept by the person who publishes, on their own machine, never in the
repository or a shared folder. A PKCS12 file, made with the JDK's `keytool`:

```sh
keytool -genkeypair -v -keystore apdustudio-upload.p12 -storetype PKCS12 \
  -alias upload -keyalg RSA -keysize 4096 -validity 10000 -dname "CN=Ialto, O=Ialto"
```

`keytool` asks for the file's password twice; a PKCS12 file has one password, so the key's
password is the same. Keep a copy of the file and its password offline. With Play App Signing, a
lost or leaked upload key can be replaced (Play Console, Test and release, App integrity, Request
upload key reset); the app signing key never leaves Google.

### Signing a build on your machine

The workflow signs with the JDK's `jarsigner`, outside Gradle (below). On your machine, Gradle
signs the release with the upload key when `android/keystore.properties`, which git ignores,
names it: `storeFile` (absolute, or from `android/`), `storePassword`, `keyAlias` and
`keyPassword`. Without the file, the release builds unsigned. Given in part, the build stops and
names what is missing, never a value.

```sh
./gradlew --no-daemon :app:bundleRelease   # app/build/outputs/bundle/release/app-release.aab
```

`-Papdustudio.versionName=1.0.0 -Papdustudio.versionCode=1000099` set the version, as the
workflow does from the tag.

### The release environment

The Android release workflow (`.github/workflows/android-release.yml`) builds the bundle in a job
without any secret, then signs it in a job of its own, with the JDK's `jarsigner` and the secrets
of the repository's `android-release` environment. Make the environment once, in GitHub
(Settings, Environments, New environment, `android-release`):

- **Deployment branches and tags:** Selected branches and tags, with one tag rule, `android-v*`,
  so that no other run reaches the key.
- **Required reviewers:** the person who publishes, with "Prevent self-review" left off. Each
  signing then waits for their approval (the run's page, Review deployments).

Then the key's holder sets its four secrets with the GitHub CLI, from the folder that holds the
key:

```sh
base64 -w 0 apdustudio-upload.p12 | gh secret set APDUSTUDIO_UPLOAD_KEYSTORE --env android-release --repo ialto/apdustudio
gh secret set APDUSTUDIO_UPLOAD_STORE_PASSWORD --env android-release --repo ialto/apdustudio
gh secret set APDUSTUDIO_UPLOAD_KEY_ALIAS --env android-release --repo ialto/apdustudio
gh secret set APDUSTUDIO_UPLOAD_KEY_PASSWORD --env android-release --repo ialto/apdustudio
```

`gh` asks for each value without showing it (the alias is `upload`; the key's password is the
file's, as above) and answers "Set Actions secret"; `gh secret list --env android-release --repo
ialto/apdustudio` then shows the four names, never their values. On macOS,
`base64 -i apdustudio-upload.p12` writes one line. In Windows PowerShell, the first line is this one,
which doesn't pipe the text: a console in UTF-8 would put a byte order mark before it, and the
signing job couldn't read the key:

```powershell
gh secret set APDUSTUDIO_UPLOAD_KEYSTORE --env android-release --repo ialto/apdustudio --body ([Convert]::ToBase64String([IO.File]::ReadAllBytes("$PWD\apdustudio-upload.p12")))
```

None of them is a secret of the repository itself, which every workflow could read: only the
signing job of a run an app tag started gets them, once approved. GitHub hides them in its log.

### The Google account that publishes

The workflows reach Google Play as a Google Cloud service account that has no key: at each run,
GitHub vouches for the repository's `android-play` environment, and Google answers with a
credential that lasts for the run (Workload Identity Federation). So there is no key to keep, to
lose or to replace. The account sees ApduStudio only. It can't publish to production, nor make a
new build, which needs the upload key; it can change the listing, and move a build Google Play has
between the test tracks, the open test included.

1. **Google Cloud.** In the [Cloud Shell](https://shell.cloud.google.com/), signed in as the
   person who publishes, with a project ID nobody else has, which the runs' public logs show.
   Google answers to this repository and its owner, by their numbers on GitHub, which no copy
   gets (`gh api repos/ialto/apdustudio --jq '.id, .owner.id'`), and there to two workflows only:
   Android release from an app tag, Android listing from `main`. Renaming the repository or one of
   the two files shuts the access until the condition is written again:

   ```sh
   project=apdustudio-play-CHOOSE
   workflows=ialto/apdustudio/.github/workflows
   gcloud projects create "$project" --name "ApduStudio on Google Play"
   gcloud config set project "$project"
   gcloud services enable androidpublisher.googleapis.com iam.googleapis.com \
     iamcredentials.googleapis.com sts.googleapis.com
   gcloud iam service-accounts create play-publisher --display-name "ApduStudio on Google Play"
   gcloud iam workload-identity-pools create github --location global --display-name GitHub
   gcloud iam workload-identity-pools providers create-oidc apdustudio --location global \
     --workload-identity-pool github \
     --issuer-uri https://token.actions.githubusercontent.com \
     --attribute-mapping "google.subject=assertion.sub,attribute.repository_id=assertion.repository_id" \
     --attribute-condition "assertion.repository_id == '1497604640' \
       && assertion.repository_owner_id == '66259114' \
       && assertion.environment == 'android-play' \
       && (assertion.workflow_ref == '$workflows/android-listing.yml@refs/heads/main' \
         || assertion.workflow_ref.startsWith('$workflows/android-release.yml@refs/tags/android-v'))"
   number="$(gcloud projects describe "$project" --format 'value(projectNumber)')"
   pool="projects/$number/locations/global/workloadIdentityPools/github"
   account="play-publisher@$project.iam.gserviceaccount.com"
   gcloud iam service-accounts add-iam-policy-binding "$account" \
     --role roles/iam.workloadIdentityUser \
     --member "principalSet://iam.googleapis.com/$pool/attribute.repository_id/1497604640"
   echo "APDUSTUDIO_PLAY_PROVIDER: $pool/providers/apdustudio"
   echo "APDUSTUDIO_PLAY_ACCOUNT:  $account"
   ```

   The account gets no role in the project: what it may do is said in the Play Console. To keep a
   trace of each credential given, turn on the Data Access audit logs of the Security Token Service
   API and the IAM Service Account Credentials API (IAM & Admin, Audit Logs).
2. **The Play Console.** Users and permissions, Invite new users, the account's address. No
   account permission; under App permissions, ApduStudio alone, with "View app information
   (read-only)", "Release apps to testing tracks", "Manage store presence" and, until the app is
   published, "Edit and delete draft apps": without it, Google Play refuses any change to the
   listing of an app that is still a draft ("The caller does not have permission"). Take that one
   away after the first publication. Leave "Release to production, exclude devices, and use Play
   App Signing" out.
3. **GitHub.** The environment `android-play` (Settings, Environments), open to the branch `main`
   and the tags `android-v*` only, with the person who publishes as its required reviewer, as for
   `android-release`: a tag carries its own version of the workflow, so their approval is what
   keeps a changed one from Google Play. Then the repository's variables, which aren't secrets:

   ```sh
   gh variable set APDUSTUDIO_PLAY_PROVIDER --repo ialto/apdustudio --body "projects/..."
   gh variable set APDUSTUDIO_PLAY_ACCOUNT --repo ialto/apdustudio --body "play-publisher@..."
   gh variable set APDUSTUDIO_PLAY_STATUS --repo ialto/apdustudio --body draft
   ```

   Set them once Google Play has the first bundle: without `APDUSTUDIO_PLAY_PROVIDER`, the
   release workflow stops at the signed bundle. `draft` leaves a build for a person to roll out in
   the console, the only way Google Play allows while the app itself is a draft there. Once the
   app is published, delete that variable: builds then reach the testers at once.

### The Play Console

The app exists in the Play Console (ApduStudio, `com.ialto.apdustudio`, free), with its
declarations answered from what the code does. When the app changes what it collects, asks or
sends, the answers change with it, and so do the privacy policy (`docs/privacy.md`, dated the day
the change goes online) and the listing.

| Declaration | Answer | Why |
|---|---|---|
| Privacy policy | `https://ialto.github.io/apdustudio/privacy/` once the site publishes it; until then, the file on GitHub, `https://github.com/ialto/apdustudio/blob/main/docs/privacy.md` | `docs/privacy.md`, shown in the app too (Settings, Privacy policy). Google Play asks every app for one |
| App access | Instructions for the linked mode, no login | No account; linking needs ApduStudio on a PC and its QR code |
| Ads | No ads | No ad library |
| Advertising ID | Not used | No `AD_ID` permission (`ManifestTest`) |
| Content rating | IARC, all other app types, every answer No | A tool, no user content, no purchases |
| Target audience | 18 and over | A tool for people who work with smart cards |
| Data safety | No data collected or shared | The card's data leaves the phone only for the PC the person paired, on the local network, end-to-end encrypted (TLS 1.3 tied to that PC's key), which Google's help leaves out of what is collected; nothing reaches Ialto or anyone else; QR frames are dropped; nothing is backed up (`AndroidManifest.xml`) |
| Government, financial, health | None | |
| Category, contact | Tools; `apdustudio@ialto.com`; `https://ialto.github.io/apdustudio/` | |
| Countries | As set for production; the closed and open tests follow it | |
| Automatic protection | Off | Open source and free: the bundle Play ships stays the one built here |

A personal developer account created after November 2023 must run a closed test with at least
12 testers for 14 days before it can publish to production; an organisation's account doesn't.
The console's dashboard says which applies.

## Each release

1. **The notes.** Write what changed for the people who use the app in
   `fastlane/metadata/android/en-US/changelogs/<versionCode>.txt`, 500 characters at most, and
   commit it. The workflow refuses a tag without them.
2. **The tag.** From the merged `main`: `git switch main && git pull && git tag
   android-v1.0.0-beta.1 && git push origin android-v1.0.0-beta.1`. The workflow checks the tag,
   runs the unit tests and lint, and builds the bundle. Its signing job then waits for your
   approval (the run's page, Review deployments; 30 days at most), signs the bundle with the
   upload key, checks the signature and shows the certificate's SHA-256. It refuses a tag
   that isn't an app tag, or that gives a versionCode out of range.
3. **The internal test.** The run's last job waits for your approval too, then sends the signed
   bundle and its notes to Google Play's internal test, with fastlane. If GitHub cancelled it
   because the listing's workflow was waiting as well, run it again. While
   `APDUSTUDIO_PLAY_STATUS` is `draft`, roll the build out in the console (Test and release,
   Internal testing). Google Play reads the R8 mapping from the bundle, to show the crashes' stack
   traces: the App bundle explorer lists it as the deobfuscation file. If it doesn't, upload the
   mapping of the run's artifact there.
4. **The listing,** when it changed: the Android listing workflow (below).
5. **The open test, then production,** once the build is tried: in the console, promote the
   internal test's release to the open test, later the open test's to production, and send each for
   review.

By hand, as for the first bundle or if the last job fails: download the run's artifact
`ApduStudio-android-<version>` (Actions, Android release, the run, Artifacts), not
`unsigned-bundle`, which is the bundle before its signature. It holds
`ApduStudio-android-<version>.aab`, its R8 mapping, and `SHA256SUMS.txt`. Check the sums
(`sha256sum -c SHA256SUMS.txt`), and that the upload key's SHA-256 in the run's log ("The bundle is
signed") is the one in the Play Console (Test and release, App integrity). Then create a release
on the internal test, upload the bundle and paste the notes.

## The listing

The page's texts and images are in `fastlane/metadata/android/en-US/`, in fastlane's layout,
with their limits in `fastlane/README.md`. The images are drawn by a unit test from the demo's
made-up card (`StoreImagesTest`), into `app/build/store/images`, then looked at and copied there.
The repository is the source: what the console holds is replaced.

The Android listing workflow sends them with fastlane (`fastlane/Fastfile`), from `main`: Actions,
Android listing, Run workflow, then your approval (Review deployments). Run it first as it is:
Google Play checks the listing and changes nothing. Then again with "Send the listing" ticked: the listing is saved in the console, where a
person sends it for review (Publishing overview). For an app already published, Google Play may
start the review at once. The internal test must have a build first: fastlane needs one to send
even the listing alone.

fastlane and all it needs are pinned, with their checksums, in `Gemfile.lock`. To change the
version, change `Gemfile`, write the lock again in a container, from `android/`, and read its diff:

```sh
docker run --rm -v "$PWD:/android" -w /android ruby:3.3 bundle lock --update
```
