# TDD Uplink

A Star Citizen trading companion for Windows and Linux, built on the community-run price data of [UEX Corp](https://uexcorp.space). "Your uplink to the Trade & Development Division."

- **Market:** current buy and sell prices at every commodity Terminal, with the age of each price, because the data is crowdsourced and can be stale.
- **Routes:** find a profitable Trade from where you are with the ship you fly.
- **Quantum Ledger:** your Trades, Runs and Profit.
- **Datarunner:** read prices from your in-game screenshots and send them to UEX after you review them, so everyone's data stays fresh.

Built with [Tauri 2](https://tauri.app), Svelte and TypeScript, with Rust for data, networking and text recognition.

## Download and install

Download the latest version from the [Releases](../../releases) page. The app checks for updates when it starts and installs one only when you accept it.

### Windows

Download the `-setup.exe` and run it. It installs for your Windows user only, so it needs no admin rights.

**The installer is not code-signed.** TDD Uplink is a free fan project and doesn't pay for a code-signing certificate, so your browser and Windows warn that the file is unknown. To install it anyway:

- **Edge** may say the file "isn't commonly downloaded": open the download's **…** menu, choose **Keep**, then **Show more** and **Keep anyway**. Chrome and Firefox may ask you to **Keep** it.
- **Windows SmartScreen** shows "Windows protected your PC": click **More info**, then **Run anyway**.

Only download the installer from this Releases page. Updates after that come through the app, which checks each one against this project's own update signature before it installs it.

### Linux

Download the `.AppImage`, make it executable (`chmod +x` on the file, or Properties → "Allow executing file as program") and run it. It needs glibc 2.39 or newer (Ubuntu 24.04+, Fedora 40+, Debian 13, Arch, CachyOS). If it doesn't start on Ubuntu, install `libfuse2t64`. Saving your UEX secret key needs a Secret Service such as GNOME Keyring or KWallet.

### Your own UEX app token (optional)

TDD Uplink comes with its own UEX app token, and every player shares its daily request quota, which resets at 00:00 GMT. If the app stops getting prices because that quota is used up, or you build the app yourself, use your own token:

1. Sign in on [UEX](https://uexcorp.space), open [My Apps](https://uexcorp.space/api/apps/) and create an app.
2. Copy its app token.
3. In TDD Uplink, open **Settings**, expand **Advanced: own app token**, click **Set your own** and paste it.

**Use built-in** switches back. Like your secret key, the token is kept in your system's credential store.

## Is this safe? Will I get banned?

As with any third-party tool, **use it at your own risk**. TDD Uplink is a fan project, not affiliated with or endorsed by Cloud Imperium Games / Roberts Space Industries or UEX Corp.

What the app does and doesn't touch, so you can judge for yourself:

- It **never reads game memory, injects anything or hooks into the game's rendering.**
- Its only game data comes from your **screenshots folder** and the **UEX API**.
- Nothing is sent to UEX without you reviewing it first.

## Privacy

TDD Uplink has no account, no telemetry and no server of its own. Everything it stores stays on your PC, in the app's data folder.

What it connects to, and why:

- **UEX Corp:** prices, Terminals, commodities and ships, cached locally to keep requests low. If you add your UEX secret key, the prices you choose to send.
- **GitHub:** checking for updates. Nothing about you is sent.

Your UEX secret key (and your own app token, if you set one) is kept in your system's credential store (Windows Credential Manager, or Secret Service on Linux), never in a file, and never written to logs.

## AI use

TDD Uplink is made by one person, with AI coding assistants as a tool. I decide what gets built, try the changes myself and fix what breaks. Bug reports go to me, not a bot.

## Credits

- Prices and game data: [UEX Corp](https://uexcorp.space), built by its community of datarunners.
- Star Citizen: [Cloud Imperium Games / Roberts Space Industries](https://robertsspaceindustries.com).

This is an unofficial fan project, made under the fan content rules in the RSI [Terms of Service](https://robertsspaceindustries.com/en/tos) (see also the [Fankit](https://robertsspaceindustries.com/Fankit)). It is not affiliated with, endorsed or sponsored by the Cloud Imperium group of companies. It is free and uses no RSI logos or game assets.

## Feedback and bug reports

Feedback and bug reports are much appreciated! Open an [issue](../../issues) with what you did, what you expected and what happened instead. A screenshot helps.

## Contributing

The code is maintained in a separate development repository and published here on each release, so accepted changes are carried over by the maintainer.

## License

[GPL-3.0-or-later](LICENSE). Star Citizen and all related names, assets and imagery are trademarks and copyright of Cloud Imperium Rights LLC and Cloud Imperium Rights Ltd.
