# Luma

A native launcher for rooted LG webOS TVs, inspired by Apple TV.

> [!NOTE]
> **This is a rewrite of [ecklf/lg-luma](https://github.com/ecklf/lg-luma)** aimed at using as
> little memory and doing as little work per frame as possible. It looks the same and has the
> same features, plus [Back returns to the last source](#back-returns-to-the-last-source), a
> [last source button](#last-source-button) and [turning off when idle](#turn-off-when-idle).
> Chinese, Japanese and Korean text is not supported.
> See [what was rewritten and what it saves](#about-this-rewrite). So far it has run on one TV, with webOS 4.10.

https://github.com/user-attachments/assets/14fb7450-6e4e-47b5-85c6-0abd6897498d

<details>
<summary>Screenshots</summary>

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/home.png" alt="Luma native Home screen, desktop preview">
    </td>
    <td width="50%" align="center">
      <img src="docs/apps.png" alt="Luma native app library, desktop preview">
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="docs/settings.png" alt="Luma native General settings, desktop preview">
    </td>
    <td width="50%" align="center">
      <img src="docs/inputs.png" alt="Luma native input pills, desktop preview">
    </td>
  </tr>
</table>

</details>

## Features

- **Apps and inputs**
  - Organize apps, pin favorites and customize input names and icons.
  - Jump to a recent app or input without returning to Home. The [App Switcher](#app-switcher)
    opens as a native overlay.
  - Press **Back** on Home to [return to the last app or input](#back-returns-to-the-last-source),
    or give a remote button the job of [swapping the last two](#last-source-button) from anywhere.
- **Home screen**
  - Upload your photos and choose a rotation interval from 1 minute to 24 hours in **Settings → Background → Rotation**. Rotation is off by default. When enabled, it also advances once when Luma starts.
  - Use built-in Weather, [Weather Forecast](WIDGETS.md#weather-forecast), stock and crypto widgets, or build your own with the [Lua Widget SDK](WIDGETS.md).
- **Remote and automation**
  - [Remap remote buttons](#remap-buttons) by app and assign actions to single, double or long presses.
  - Trigger webhooks from Home with [Invoke Endpoint widgets](#invoke-endpoint-widgets).
  - The TV [turns off after 15 minutes without input](#turn-off-when-idle) while Luma is on screen.
- **Control Center**
  - [Pair a phone or computer](#device-pairing-web-access) to manage Luma. Enable **Full Control**
    to use it as a TV remote with a live preview.
  - [Share guest Wi-Fi](#control-center-and-guest-wi-fi) with an on-screen QR code.

Luma is available in **18 languages**. Find the **in-app updater** under **Settings → System**.
Use the bell beside Check or Install to mute update notifications. Luma will still check for updates.

Replay the latest feature guide under **Settings → System → What’s new** on the TV or a paired
device. Turn off **Show What’s new updates** in the same menu to skip future guides at startup.

## About this rewrite

Based on Luma 3.28.0. Rewritten: text and fonts, vector artwork, image loading, translations, the
drawing code and most of what runs every frame. Kept from upstream, with small changes: layout and
navigation, widgets, TV services, the button mapper, the App Switcher, companion pages and installer
scripts.

| Desktop measurement           | Scene       | Upstream | This rewrite |
| ----------------------------- | ----------- | -------: | -----------: |
| Heap in use once settled      | Home        |   3.5 MB |       0.4 MB |
|                               | App library |   3.9 MB |       0.5 MB |
| Peak heap while starting      | Home        |  23.3 MB |      17.1 MB |
| Allocations per redrawn frame | Home        |      586 |           88 |
|                               | App library |    1,007 |          123 |
| CPU instructions per frame    | Home        |     567k |         349k |
|                               | App library |   1,198k |         800k |
| Image and card textures       | App library |  31.7 MB |      13.4 MB |

Measured on a desktop with software rendering, on the same scenes and settings. They compare the two
versions; they are **not TV measurements**. Instructions are for the main thread, without the graphics
driver. Frame times on the desktop were about the same, because software rendering dominates them.

On an LG TV with webOS 4.10, on Home, two cold starts each:

| TV measurement              | Upstream | This rewrite |
| --------------------------- | -------: | -----------: |
| Private memory              |  20.1 MB |      12.9 MB |
| Resident memory             |  71.9 MB |      57.7 MB |
| CPU time to start, warm     |    2.6 s |        2.3 s |
| CPU time for 20 key presses |   0.25 s |       0.21 s |

The very first start after installing takes 3.0 s of CPU time, because it rebuilds the image cache.

Screenshots of 14 scenes differ from upstream by at most 2 of 255 levels in any colour channel, apart
from the new row in Settings.

- **Fonts and logos are mapped, not loaded.** They are stored in the form they are used in, so the
  system can share and drop their pages.
- **Graphics memory:** smaller vertices, one shared index buffer, small card surfaces, and app icons
  that live on the GPU only.
- **Per frame:** labels, translations and file paths are shared instead of copied, and the data for
  paired devices is only gathered while Device Pairing is on.
- **In the background:** ten seconds after you open an app, Luma gives back everything the Home
  screen on display does not need.

The IPK is 7.9 MB instead of 19.6 MB, because the Chinese and Korean fonts are gone.

## Compatibility

The reports below are for upstream Luma. This rewrite keeps its app ID, TV integration and webOS
build. It has been checked on one webOS 4.10 TV with Home Chooser, and not on the other versions below.

Luma targets rooted LG TVs running **webOS 4 or newer**. Support for replacing LG Home varies
by model and firmware.

<details>
<summary>Community reports by webOS version and TV model</summary>

### webOS 4

| TV                                                                              | Model identifier | Home Chooser | Home (old takeover)  |
| ------------------------------------------------------------------------------- | ---------------- | ------------ | -------------------- |
| [LG B8](https://github.com/ecklf/lg-luma/issues/338)                            | `OLED55B8PLA`    | ✅           | Unknown              |
| [LG B9](https://github.com/ecklf/lg-luma/issues/172)                            | `OLED55B9PLA`    | ✅           | Unknown              |
| [LG C8](https://github.com/ecklf/lg-luma/issues/216)                            | `OLED65C8*`      | ✅           | ❌                   |
| LG C9                                                                           | `OLED65C97LA`    | ✅           | Unknown              |
| [LG C9](https://github.com/ecklf/lg-luma/issues/189)                            | `OLED65C9PLA`    | ✅           | ❌                   |
| LG UM7450                                                                       | `UM74507LA`      | ✅           | ❌                   |
| [LG UM7600](https://github.com/ecklf/lg-luma/issues/98#issuecomment-6504239681) | `65UM7600PTA`    | ✅           | Patched scripts only |

### webOS 5

| TV                                                                           | Model identifier | Home Chooser | Home (old takeover) |
| ---------------------------------------------------------------------------- | ---------------- | ------------ | ------------------- |
| [LG CX](https://github.com/ecklf/lg-luma/issues/109#issuecomment-6558898333) | `OLED55CXAUA`    | ✅           | ✅                  |
| [LG GX](https://github.com/ecklf/lg-luma/issues/205)                         | `OLED65GXPUA`    | ✅           | ✅                  |
| LG UN7100                                                                    | `49UN71006LB`    | ✅           | ✅                  |

### webOS 6

| TV                                                            | Model identifier | Home Chooser                                               | Home (old takeover)  |
| ------------------------------------------------------------- | ---------------- | ---------------------------------------------------------- | -------------------- |
| LG B1                                                         | `OLED65B19LA`    | ✅                                                         | ✅                   |
| LG C1                                                         | `OLED48C1KNB`    | ✅                                                         | ✅                   |
| [LG C1](https://github.com/ecklf/lg-luma/issues/208)          | `OLED65C15LA`    | ✅                                                         | ✅, startup caveat   |
| [LG C1, 65-inch](https://github.com/ecklf/lg-luma/issues/407) | `OLED65C1*`      | [✅, caveats](https://github.com/ecklf/lg-luma/issues/407) | ✅                   |
| [LG G1](https://github.com/ecklf/lg-luma/issues/125)          | `OLED65G13LA`    | ✅                                                         | ✅, cold-boot caveat |
| LG G1                                                         | `OLED65G1RLA`    | ✅                                                         | ✅                   |
| [LG NANO77](https://github.com/ecklf/lg-luma/issues/399)      | `50NANO773PA`    | ✅, 0.2.0 failed                                           | ✅                   |
| LG UP8000                                                     | `86UP80009LA`    | ✅                                                         | Unknown              |

### webOS 22 (7.x)

| TV / monitor                                                                     | Model identifier | Home Chooser | Home (old takeover) |
| -------------------------------------------------------------------------------- | ---------------- | ------------ | ------------------- |
| [LG SQ700S](https://github.com/ecklf/lg-luma/issues/181#issuecomment-6530301629) | `43SQ700S-WB`    | ✅           | ❌                  |

### webOS 23 (8.x)

| TV / monitor                                            | Model identifier | Home Chooser | Home (old takeover) |
| ------------------------------------------------------- | ---------------- | ------------ | ------------------- |
| [LG SR50F](https://github.com/ecklf/lg-luma/issues/181) | `32SR50F`        | ✅           | ❌                  |

### webOS 24

| TV        | Model identifier | Home Chooser | Home (old takeover) |
| --------- | ---------------- | ------------ | ------------------- |
| LG G4     | `OLED65G46LA`    | ✅           | ✅                  |
| LG B2     | `OLED65B29LA`    | ✅           | ✅                  |
| LG QNED81 | `50QNED816RE`    | ✅           | ✅                  |

### webOS 25

| TV                                                                          | Model identifier | Home Chooser | Home (old takeover) |
| --------------------------------------------------------------------------- | ---------------- | ------------ | ------------------- |
| LG B5                                                                       | `OLED77B5PUA`    | ✅           | ✅                  |
| LG C2                                                                       | `OLED42C2PSA`    | ✅           | ✅                  |
| LG C2                                                                       | `OLED65C2*`      | ✅           | Unknown             |
| LG C2                                                                       | `OLED77C2*`      | ✅           | Unknown             |
| [LG C3](https://github.com/ecklf/lg-luma/issues/79#issuecomment-6933087969) | `OLED48C34LA`    | ✅           | ✅                  |
| LG C4                                                                       | `OLED42C4*`      | ✅           | ✅                  |
| LG G3                                                                       | `OLED??G3*`      | ✅           | Unknown             |
| [LG G4](https://github.com/ecklf/lg-luma/issues/156)                        | `OLED77G48LW`    | ✅           | ✅, preload caveat  |
| LG NANO77                                                                   | `55NANO776RA`    | ✅           | ✅                  |
| LG QNED86                                                                   | `55QNED86T6A`    | ✅           | Unknown             |
| LG UT8050                                                                   | `50UT8050*`      | ✅           | ✅                  |

### webOS 26

| TV                                                                          | Model identifier      | Home Chooser | Home (old takeover)                               |
| --------------------------------------------------------------------------- | --------------------- | ------------ | ------------------------------------------------- |
| LG C2                                                                       | `OLED65C2PSA`         | ✅           | ✅                                                |
| LG C3                                                                       | `OLED65C31LA`         | ✅           | ✅                                                |
| LG C3                                                                       | `OLED65C36LC`         | ✅           | ✅                                                |
| LG C4                                                                       | `OLED77C44LA`         | ✅           | ✅                                                |
| LG C5                                                                       | `OLED55C57LA`         | ✅           | ✅                                                |
| LG C5                                                                       | `OLED55C5PSA`         | ✅           | Unknown                                           |
| LG C6                                                                       | `OLED65C6*`           | ✅           | [✅](https://github.com/ecklf/lg-luma/issues/170) |
| LG C6                                                                       | `OLED77C6*`           | ✅           | ✅                                                |
| [LG G5](https://github.com/ecklf/lg-luma/issues/79#issuecomment-6600879821) | `OLED65G57LW`         | ✅           | ✅                                                |
| LG G5                                                                       | `OLED83G5WUA.BUSYDJR` | ✅           | ✅                                                |
| LG G5                                                                       | `OLED77G5WUA.DUSQLJR` | ✅           | ✅                                                |

### webOS version not reported

| TV                                                            | Model identifier | Home Chooser | Home (old takeover) |
| ------------------------------------------------------------- | ---------------- | ------------ | ------------------- |
| [LG G6, 65-inch](https://github.com/ecklf/lg-luma/issues/410) | Not reported     | Unknown      | Unknown             |

</details>

## Installation

This fork has no prebuilt releases yet. To run the rewrite, [build it from source](#development) and
install the IPK manually as described below. **The Luma in Homebrew Channel is upstream's version.**
Both use the app ID `com.ecklf.luma`, so one replaces the other and your settings carry over. The
in-app updater looks for releases of this fork only.

### Homebrew Channel (upstream version)

1. Give Homebrew Channel root access. On webOS 26, use version **0.8.0 or newer**.
2. Find **Luma** in the default [webOS Homebrew apps repository](https://github.com/webosbrew/apps-repo) and select **Install**.
3. Open **Luma** from the TV menu. To open it with the Home button, see [Replacing LG Home](#replacing-lg-home).

We recommend enabling **Quick Start+** if your TV supports it.

<details>
<summary>Install an IPK manually with webOS Dev Manager or SSH</summary>

[Build the ARM IPK from source](#development), or download one from
[Releases](https://github.com/paxthemax/lg-luma/releases) once this fork has any. Homebrew Channel still needs root access.

### webOS Dev Manager

Open [webOS Dev Manager](https://github.com/webosbrew/dev-manager-desktop), connect to the TV's
IP address on port **22** as **root**, and install the IPK.

### SSH

On your computer, replace `TV_IP` with your TV's IP address and adjust the IPK path if needed:

```sh
scp -O dist/com.ecklf.luma_3.28.0_arm.ipk root@TV_IP:/tmp/luma.ipk
ssh root@TV_IP
```

In the TV's root shell:

```sh
luna-send -i luna://com.webos.appInstallService/dev/install \
  '{"id":"com.ecklf.luma","ipkUrl":"/tmp/luma.ipk","subscribe":true}'
```

Wait for installation to succeed, then press Ctrl+C to close the subscription.
Fully close and reopen Luma after a manual update.

</details>

## Replacing LG Home

### Home Chooser

We recommend [Home Chooser](https://github.com/webosbrew/home-chooser/) to make Luma your default Home screen.

> [!IMPORTANT]
> Disable any previous takeover, autostart or Home button mapping **before selecting Luma**.
> See **Old methods** below for instructions.

1. Install **Home Chooser** from Homebrew Channel and open it to finish root setup.
2. Select **Luma** and confirm.
3. Press **Home** on your remote to try it.

<details>
<summary>Old methods</summary>

### Switching to Home Chooser

Disable only the methods you previously enabled. Run shell commands over SSH as root on the TV.

- **Home takeover:** `sh /var/lib/luma-home/home.sh disable` (`restore` also works).
- **Autostart:** `sh /media/developer/apps/usr/palm/applications/com.ecklf.luma/autostart.sh disable`.
- **Home button mapping:** Set **Settings → Remote → Open Luma with** to **Off**, or remove the Home action in [LG Input Hook](https://github.com/Simon34545/lginputhook) or your other mapper.

### Takeover Method

Takeover temporarily mounts Luma over LG Home on **webOS 5, 6, 24, 25 and 26**. It does not
delete LG Home. **Disable takeover before uninstalling Luma.** Otherwise LG Home returns on
reboot, but the leftover boot hook logs an error. You don't need to reset the TV.

Check that Luma opens normally. Disable autostart, any Home button mapping and any other Home
replacement before enabling takeover:

```sh
APP=/media/developer/apps/usr/palm/applications/com.ecklf.luma
sh "$APP/home.sh" enable
```

Check the status with `sh /var/lib/luma-home/home.sh status`. The boot log is at
`/var/lib/luma-home/boot.log`. See the [development guide](development.md#optional-native-home-integration)
for implementation details.

<details>
<summary>Method for webOS 5 / 6 / 24</summary>

On **webOS 5, 6 and 24**, SAM cannot reread a mounted Home manifest, so `home.sh enable` instead
bind-mounts Luma's executable over LG's `/usr/bin/com.webos.app.home`. LG's Home manifest stays
in place and Luma registers with SAM itself, so the Home key brings the running Luma back instead
of restarting it. The commands and the cold-boot hook are the same.

webOS 24 belongs here rather than with 25/26 because its SAM has no `releaseBlockSystemApp`, so a
mounted Home manifest is never reread and the manifest method fails on that missing method.

On webOS 5/6, a cold boot opens Luma at about 20 s instead of after the Homebrew hook (~50 s or
later). The Homebrew hooks start late, but LG's service hub reads `/var/luna-service2` at
`core-boot-done`. `home.sh enable` therefore also registers a small root helper there
(`com.webos.service.lumahome`, a copy of the package's `luma-early` in `/var/lib/luma-home`) and adds
a compositor key filter (`home-filter.js`) to LG's chain. While the TV boots, the filter asks the
helper to mount Luma and then opens Home. If this fails, the cold-boot hook mounts Luma as before.
Keys pass through the filter unchanged, and `home.sh disable` removes both. The early-boot timing
has not been verified on webOS 24.

On webOS 5/6, Home takeover preserves the TV's input policy. An experimental
[power-on and Back/Exit policy](#optional-power-on-and-backexit-policy-webos-56) can open Luma
instead of the last input; tested on webOS 5.6.2 only, not verified on webOS 24.

The key filter does not draw a boot logo or spinner. LG controls the boot display until Luma's
window opens. After updating an existing takeover installation, rerun the updated package's
`home.sh enable` to replace the copied filter, then reboot to clear its old compositor context.
The former `loading-screen` command is no longer available.

</details>

<details>
<summary>Method for webOS 25 / 26</summary>

Mounts Luma over the system Home app and reapplies the mount at cold boot. The launch splash
uses a centered Luma logo on a dark-gray background, independent of your selected wallpaper.
Normal app launches and staged Home launches use the same static image, with no runtime splash updates.
LG Home's original files remain underneath, using the same approach as
[Glasshouse Home](https://github.com/rorygallagher2024/glasshouse/blob/main/server/lib/home-takeover.js).

</details>

### Autostart Method

Open Luma 25 seconds after a full cold boot. Run in the TV's root SSH shell:

```sh
sh /media/developer/apps/usr/palm/applications/com.ecklf.luma/autostart.sh enable
```

Use this when takeover is disabled. It launches Luma as a regular app and does not remap the Home button.

Disable before enabling takeover or uninstalling Luma:

```sh
sh /media/developer/apps/usr/palm/applications/com.ecklf.luma/autostart.sh disable
```

### Optional power-on and Back/Exit policy (webOS 5/6)

Requires executable Home takeover; this command is not supported on webOS 25/26's manifest method.
On webOS 25, LG provides **Settings → General → System → Additional Settings → Home Settings →
Power On Screen → Home** for startup selection ([LG guide](https://www.lg.com/us/support/help-library/lg-tv-choosing-your-power-on-screen--20154629491064)).
That setting does not configure Back/Exit behavior or guarantee Luma launches after takeover.

Home takeover alone preserves the TV's input policy. After enabling Home takeover, owners who
want Luma instead of the last TV input at power-on and after leaving apps can explicitly run:

```sh
sh /var/lib/luma-home/home.sh startup-home on
# Restore the saved power-on and Back/Exit input while keeping Home takeover:
sh /var/lib/luma-home/home.sh startup-home off
```

Select the desired fallback TV input before opting in. This experimental policy pins EIM's
last-input file read-only; tested on webOS 5.6.2 only. Disabling takeover also restores the saved
input. Existing draft installations without a saved prior setting use the input recorded in
EIM's `appId` as their migration fallback.

### Remote button shortcut (experimental)

After you [set up the mapper](#remap-buttons), open **Settings → Remote → Open Luma with** and
pick Home, a color button, or a spare app button. Choose **Off** to remove the shortcut.
Leave Home unmapped if you use Home Chooser or Home takeover.

#### Test other buttons from a root shell

Stop any other remapper first. Nothing is saved.

```sh
cd /media/developer/apps/usr/palm/applications/com.ecklf.luma
./luma-helper shortcut replace netflix
```

Wait for `Luma shortcut ready`, press **Netflix**, and check Back, volume, and navigation.
Press Ctrl+C to restore the button.

| `./luma-helper shortcut` arguments        | What happens                                                                     |
| ----------------------------------------- | -------------------------------------------------------------------------------- |
| `replace netflix` or `replace-ir netflix` | Remap Netflix on Bluetooth or infrared. Other buttons pass through.              |
| `replace-both netflix`                    | Use Bluetooth (required) and infrared (if available).                            |
| `hold blue`                               | Hold Blue for at least one second and release. The app still receives the press. |
| `buttons`                                 | List supported button names. Codes vary by remote.                               |

On webOS 10, the helper waits until Luma has run for 3.2 seconds before relaunching it.
If another app takes focus during the wait, the helper drops the request.

</details>

<details>
<summary>Open Luma as a TV input on older webOS versions</summary>

1. Turn on **Settings → System → Show as TV input (older webOS versions)**.
2. Select **Luma** in LG’s input picker.
3. To start in Luma, choose **Last Input** in the TV’s startup settings if available.
4. Switch to HDMI or Live TV before turning this feature off.

</details>

## Feature setup

### Remap buttons

Luma includes a button mapper. On the TV or a [paired device](#device-pairing-web-access),
choose **Settings → Remote → Set up mapper**. It starts now and at boot.

1. On first setup, press a remote button. **OK** opens the button list. **Back** skips this step.
2. Choose **Single press**, **Long press**, or **Double press**.
3. Choose **Open an app** and select an app to save.

Use **Map button** to add another mapping. To remove one, open the button and choose
**Restore default action**.

<details>
<summary>App rules, Home Assistant, backups and troubleshooting</summary>

If Luma misses a press, choose **Try again** or **Choose a button by name**. Check the key
code if the label differs. Keep another way to navigate before remapping navigation keys.

- **Advanced → Open an app with parameters** lets you test a launch or edit parameters.
- **App rules** override a button in specific apps. Other apps use the default mapping
  or the button's usual action.
- **Devices & automation → Home Assistant** takes a webhook URL. Confirming a test runs
  the action immediately. Only pair devices you trust.

Under **Remote → Settings**, you can toggle the **Magic Remote pointer** for the whole TV.

- **Backup and restore** saves mappings on the TV. Copy
  `/var/lib/webosbrew/magic-mapper/mappings.json` over SSH for an external backup.
  Keep it private. It can contain webhook URLs and headers.
- **Reset to defaults** clears all mappings, including Luma, App Switcher, Quick Settings and Advanced Settings shortcuts,
  and turns the pointer on. The mapper stays enabled and keeps your backup.

To switch to Luma, back up and uninstall the other mapper, then select **Check again**.
For leftover startup scripts, choose **Disable at startup**, review the filenames, and
confirm. **Restore at startup** restores eligible backups. If prompted, restart the TV
fully. Standby keeps the session alive.

Before switching away or uninstalling Luma, choose **Remote → Settings → Disable mapper**.
If startup failed, choose **Disable mapper** under **Remote**. This removes the startup
script and clears the Luma shortcut unless there's a conflict. Other mappings stay saved.

</details>

### Back returns to the last source

On the Home screen, press **Back** once to return to the app or HDMI input you came from. If a menu
is open, Back closes it first. From the app library or Settings, the first press goes Home.

Luma asks the TV for its recent apps and inputs, as the App Switcher does. If the TV does not answer,
it uses the last app or input you opened from Luma. Holding Back does not trigger this, so it can still open the App Switcher.

To turn this off, use **Settings → General → Back on Home returns to last source** on the TV or a
paired device.

### Last source button

Pick a button that swaps the last two apps or inputs, like the last-channel key of a TV remote: from
HDMI 1 to Netflix, and back with the next press. Nothing of Luma appears in between.

1. [Set up the mapper](#remap-buttons).
2. Open **Settings → Remote → Go to last source with** on the TV or a paired device.
3. Choose a free gesture, such as **Back (Double press)**. **Off** removes it.

### Turn off when idle

While Luma or LG's screen saver over it is on screen, the TV turns off after 15 minutes without input.
A minute before, Luma says so; press any button to keep the TV on. Luma never turns the TV off while
another app or an input is on screen.

Change the time, or choose **Off**, under **Settings → General → Turn off when idle** on the TV or a
paired device.

### App Switcher

After a fresh [mapper setup](#remap-buttons), hold **Back** for more than a second to open the
App Switcher. Existing shortcuts stay unchanged. To change or disable yours, go to
**Settings → Remote → Open App Switcher with**.

To skip the recent apps shelf, go to **Settings → Remote** on the TV or a paired device.
Choose **Open Quick Settings with** for the input list or **Open Advanced Settings with**
for Picture. Pick a free gesture, such as **Settings (Single press)**. Both shortcuts start
off. Choosing **Off** later removes only that shortcut.

On a [paired device](#device-pairing-web-access) with **Full Control** connected, tap
**App Switcher** below the D-pad. The top row has **Quick Settings** (two switches) and
**Advanced Settings** (gear). All three work without a button mapping or live preview.

If you open Quick or Advanced Settings directly, press **Back** from its main list to dismiss it.
If you navigate there from the App Switcher, **Back** retraces your steps.

- **Switch apps:** Browse with **Left**, **Right** or the wheel. Press **OK** to open an app,
  **Up** to remove it from history or **Back** to close the switcher.
- **Switch inputs or adjust the TV:** Press **Down** for [Quick Settings](docs/switcher-inputs.jpg).
  From **Screen off**, press **Down** to open [Advanced](docs/integrated-switcher.md#advanced-settings).
- **Customize the switcher:** In **Settings → General → App Switcher**, choose an animation
  or turn on **Show time and date**.

### Device Pairing (web access)

1. On the TV, open **Settings → Control Center → Device Pairing → Pair a device**.
2. On a phone or computer on the same trusted network, scan the QR code or open the address shown and enter the PIN.
3. Choose **Settings** to customize Luma or **Remote** to control it.
4. To control the TV outside Luma, enable **Full Control** in **Device Pairing** and approve the prompt on the TV. This applies to all paired devices.

On wide screens, **Remote** opens with a live preview. On phones, tap the monitor button to
show or hide it. Protected video may appear black. The remote works without the preview.

You can browse **Settings → Remote** on the TV with the web remote. Press **Back** to return
to the sidebar. To change button mappings from your phone, use **Settings → Remote** on the
paired page instead. The TV’s mapping editor stays private.

After an update, open the same TV address in the same browser. If the address changed or the
browser lost its cookie, pair again and remove the old entry from the TV.

### Control Center and guest Wi-Fi

1. On the TV, open **Settings → Control Center → Guest Wi-Fi**.
2. Enter your guest network name and password, then enable sharing.
3. Select the clock in the top-right corner, then **Guest Wi-Fi**. Guests can scan the QR code to join.

The password and QR code stay on the TV. Neither appears in the paired device’s live preview.

### Home widgets

Open **Settings → Widgets → Add widget** on the TV or a paired device. Select a widget in the
grid to move or configure it. For example, **Stocks** lets you find stocks, funds and indices by
name or symbol.

To create your own, open **Widgets → Lua widgets** on a paired device. Start with a
[copy of a built-in widget](WIDGETS.md#customize-a-built-in-widget) or follow the
[Widget SDK examples](WIDGETS.md). Try **lights.lua** to preview a list of rooms or
**media.lua** to browse a queue. Use **visitors.lua** for a daily history.
[Bind actions](WIDGETS.md#lists-details-and-actions)
separately from the script. Preview never sends a request.

#### Invoke Endpoint widgets

1. Choose **Add widget → Invoke Endpoint**. To set it up on another device, select
   **Edit on phone or computer** on the TV and scan the QR code.
2. Enter a name and URL, choose **POST** or **GET**, pick an icon and save.
3. On Home, highlight the widget and press **OK** to send the request once.

Removing a widget from Home keeps its configuration under **Invoke Endpoint**. Recreate any
old app-style shortcuts here.

#### Build a widget with a coding agent

Install the [Luma widget skill](skills/luma-widget/SKILL.md) in your project directory.
You can also copy this command from **Widgets → Lua widgets** on a paired device:

```sh
npx skills add ecklf/lg-luma --skill luma-widget
```

Ask your agent, for example:

> Use the luma-widget skill to build a 2×1 forecast widget for my Open-Meteo mirror.
> Show today's low and high and the next two days. Include sample JSON so I can preview it offline.

On a [paired phone or computer](#device-pairing-web-access), open **Widgets → Lua widgets → Import .lua**.
Choose the generated file, paste the sample JSON and select **Preview**. For a live feed,
enter the URL under **JSON · GET**, then **Save**. Offline widgets need no URL.

Use **Export .lua** to share the script without your settings or feed URL.

## Development

From the repository root, with Nix flakes enabled:

```sh
nix develop
pnpm install --frozen-lockfile
```

### Preview

```sh
pnpm assets
pnpm dev
```

The desktop preview uses sample apps and separate preferences. It never calls TV services.
Run `pnpm dev --test-extra-apps 120` to try a longer app grid.

### Build for webOS

```sh
pnpm sdk
pnpm run package
```

Run `pnpm sdk` once per checkout. Set `WEBOS_NDK` only to use a different SDK. The build
writes `com.ecklf.luma_3.28.0_arm.ipk`, checksums and the Homebrew feed to `dist/`.

See the [development guide](development.md) for controls, tests, rendering and
[TV startup diagnostics](development.md#tv-startup-diagnostics). The
[App Switcher notes](docs/integrated-switcher.md) cover testing the overlay on a TV.

## License

Luma was created by [ecklf](https://github.com/ecklf/lg-luma) and its contributors. The original code
and this rewrite are licensed under [MIT](license).

Third-party icons, fonts, and other assets have their own licenses; see [Attributions](assets/attributions.txt).
