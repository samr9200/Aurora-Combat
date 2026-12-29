# Combat preferences

Open **Preferences › World and rendering › Combat**. The Aiming tab contains mouselook, shoulder camera and aim-down-sights settings. Feedback contains hitmarkers, damage reports, kill feed and rez queue warnings. Factions contains the identity color rules. The regular crosshair shape, colour, and size are under **Camera › Mouselook**.

The shoulder camera is an optional desktop mouselook view. Signed shoulder offset chooses the side, and distance and height adjust framing. The rendered camera follows the avatar's animated eye height when walking and crouching. The desktop view converges with the normal mouselook aim ray at 30 metres. Close targets may show parallax between the reticle and the weapon. Scripted controls and the simulator's aim origin stay on the unshifted mouselook view. When the shoulder camera is enabled, the Aiming tab previews a locally animated copy of the current outfit walking, sweeping the camera and crouching. Individual motions can also be selected. The camera and faction previews draw the resident scene meshes and texture slots through a small offscreen GPU pass. The animated shoulder view uses its own local skeleton and updates at up to 60 FPS. While the preview is visible, the desktop viewer temporarily caps its frame rate at 30 FPS and suspends frame generation.

With aim-down-sights enabled, hold the right mouse button in mouselook to zoom. Aiming field of view, mouse sensitivity multiplier, and transition time are configurable. Setting the transition to zero makes zoom immediate.

## Combat2 and the Aurora bridge

Enable **Use the Aurora bridge** under **Preferences › Aurora › Behavior**. Then enable the desired feedback under **World and rendering › Combat**. Aurora installs or upgrades its bridge automatically. The bridge listens to the simulator's [Combat2 log](https://wiki.secondlife.com/wiki/Combat_Log) while hitmarkers, damage reports, or the kill feed are enabled. It delivers selected events privately to the viewer, which uses them for the HUD. If you wore the [standalone diagnostic relay](combat_relay.lsl), detach it after switching to the built-in bridge to avoid counting events twice.

Hitmarkers and damage reports show outgoing scripted damage while aiming in mouselook. The kill feed shows deaths separately. Combat2 events can arrive in simulator batches, so feedback can arrive after the shot. Rez queue warnings follow simulator download and upload queue statistics. They are a regional signal and do not report the completion of an individual scripted rez.

The enabled kill feed has a live, movable sample while the Feedback tab is open. Hold Alt near viewport edges to snap it using the standard window positioning controls. Its viewport-relative position, alignment, scale, background opacity, display time, entry count, icon display, final damage display and name colors are saved in preferences. Damage icons follow Soapstorm's Combat2 mapping. The bridge includes final damage in a death report when a matching damage event occurs in the same simulator batch.

Under **Combat › Factions**, enable **Color by faction** and create a local faction name. Assign actual Second Life groups from My groups, Nearby groups or the directory search. The rules use group UUIDs, support multiple groups, and apply to nameplates, map markers, floating UI nearby-chat popups and the combat HUD. Choose faction or relation priority when both supply an assigned color. Individual marks take precedence; earlier faction rules win when multiple factions match. The Factions tab previews a selected faction and relationship across nameplates, chat, map markers and the kill feed. A shortcut remains in the Avatar name color settings.

For nearby avatars with a visible group title, the Aurora bridge samples the groups of their public attachments. When the available observations agree, Aurora uses that group ahead of the public profile list. This works independently of whether the group appears in the avatar's profile. Second Life provides no direct active-group UUID for other avatars; the attachment group is an inference, and missing or conflicting observations fall back to public profile memberships. Hidden titles are not queried.

## Projectile motion and battle profiling

**Combat › Performance** includes smooth bullet travel, enabled by default. This affects local presentation only. The simulator still determines collisions and damage.

To investigate a firefight, start the battle profiler, close Preferences and play normally. Return here and choose **Stop and save**, then **Open folder**. The compressed JSON file stays on your computer. It includes frame timing, object activity, simulator statistics, region transitions and significant camera movements. Hardware details are optional and off by default. Review recordings before sharing them. These are viewer observations and cannot establish which resident caused a simulator queue.

## Offline validation

Set `AURORA_DEMO=1` and `AURORA_DEMO_COMBAT_FEEDBACK=1`, then combine with `AURORA_DEMO_CAMERA=ml`. Capture around frame 642 for the hitmarker, damage report, kill feed, and queue warning. The queue clears at frame 675.

For the shoulder camera use `AURORA_DEMO_CAMERA=ml` with `AURORA_DEMO_COMBAT_CAMERA=shoulder`. For ADS use `AURORA_DEMO_CAMERA=ml-zoom` with `AURORA_DEMO_COMBAT_CAMERA=ads`.

Use `AURORA_DEMO_OPTIONS=avatars:group-colors` to show the group color rules and `AURORA_DEMO_OPTIONS=avatars:group-picker` to open the themed group picker with a sample local faction.

Combat feedback and camera options are Rust implementations inspired by Soapstorm. `SSKF|` is retained for relay interoperability. The LSL example implements the documented Second Life Combat2 log interface.

## Windows builds and updates

Use `scripts/build-combat.ps1` for a local build and launch `target/debug/aurora-combat.exe` (or `target/release/aurora-combat.exe` for a release build). Package that executable with `scripts/package-combat.ps1`. The installer reuses the registered Combat folder. Close running copies before updating. On Windows, settings live under `%APPDATA%\aurora-combat\AuroraCombat\config` and local data, logs and cache under `%LOCALAPPDATA%\aurora-combat\AuroraCombat`. On first launch, if the shared Aurora profile contains Combat settings, the viewer imports Combat, camera and appearance preferences. It leaves the old profile in place. Sign in again to save an account in Combat.

### Signed Windows updates

Install 1.0.1 manually using the Setup ZIP when upgrading from 1.0.0.
From 1.0.1, the viewer checks this project's GitHub Releases and verifies
signed update checksums and policy before offering an update. The update
signature is separate from Windows Authenticode. The setup executable has
no publisher certificate.

To prepare a stable release, run **Prepare Aurora Combat release** on
`main` with a new tag such as `v1.0.1`. The build uses a temporary tag
on the runner. A separate job signs the metadata using the main-only
`release` environment and creates a draft targeting the tested commit.
Review the draft and test the Setup ZIP before publishing. Keep the
`Aurora-Combat-v1.0.1-windows-x64.zip` update archive, its checksum and
signature, the policy and its signature together with the installer and
source files. A draft is invisible to the viewer.

Keep the signing secret in GitHub. To rotate it, follow the overlapping
key procedure in [UPDATES.md](UPDATES.md) and retain both signatures for
older clients. Never replace the only trusted secret in place.

## Privacy

Aurora Combat uses a separate profile, cache and credential store. It does not import account lists, passwords, proxy credentials, chat logs or cached assets. Login and in-world activity use your selected grid. News and release checks contact GitHub, which receives network information such as your IP address. Bug reports and crash reports go to the Combat project on GitHub when you submit them. Review the text before posting to a public issue.

## Updates

Download version 1.0.0 manually from [GitHub Releases](https://github.com/samr9200/Aurora-Combat/releases). This Windows build is unsigned. Automatic updates require a trusted Combat release key and signed update archives. They are disabled in builds without a key.
