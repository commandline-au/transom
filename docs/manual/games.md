# Games

Windows games run on Transom in two ways: through Steam or Heroic, which use
Proton, or on their own like any other Windows program.

## Check for anti-cheat first

**Some online games can't run on Transom, and nothing will change that.** Their
anti-cheat has to run inside Windows itself, or their makers block everything but
Windows. Valorant, League of Legends, Fortnite, Call of Duty and Battlefield are
among them.

Games with Easy Anti-Cheat or BattlEye work when their maker allows it.
`https://areweanticheatyet.com` lists which do. If Transom finds a game with
anti-cheat installed, it tells you once.

## Play Steam games

1. Open **Software** from the start menu, and install **Steam**.
2. Sign in, and install a game.
3. If Steam says the game isn't available for Linux, open Steam's settings, find
   **Compatibility**, and turn on Steam Play for other titles.

**If Valve rates a game Verified or Playable on the Steam Deck, we support it.** If
one of those fails, report it: fixing it is our job. Many others work too, but we
don't promise them.

## Play Epic, GOG and Amazon games

Install **Heroic Games Launcher** from Software, and sign in to your stores there.

## Play a game from a folder or an installer

Run or install it like any Windows program: see [Windows
programs](windows-programs.md).

## Keep games on the right drive

Put Steam and Heroic libraries on Transom's own disk, or on a drive formatted for
Linux. **Games are unreliable from a Windows (NTFS) drive**, even when they start.

Steam can't see your other drives until you allow it. For drive D:, in Terminal:

```
flatpak override --user --filesystem=/volumes/D com.valvesoftware.Steam
```

Then restart Steam, and add the drive in its storage settings.

## Give a game priority

**Game Mode** puts a game at the front of the queue for the processor, holds back
background services and servers, and runs the computer at full speed until the game
ends.

| For | Do this |
|---|---|
| A Steam game | In the game's properties, set the launch options to `gamemoderun %command%` |
| A Heroic game | Turn on Game Mode in the game's settings |
| An installed Windows program | `transom admin bottle set NAME app game yes` |
| Anything else | Run `transom game-mode` in Terminal, and press Ctrl+C when you've finished |

## Help an older graphics card

A game can draw at a smaller size and be scaled up to fill the screen. It looks a
little softer and runs faster. For an installed Windows program:

```
transom admin bottle set NAME graphics upscale fsr
transom admin bottle set NAME graphics render 1280x720
```

`nis` is another method to try. Both need a graphics card with Vulkan. Without it,
the game won't start, so set `upscale` back to `none`.

## Games we've tried

On a 2012 laptop with AMD graphics:

| Game | From | Result |
|---|---|---|
| Anno 2070 | Steam | Plays |
| Command & Conquer Remastered | Steam | Plays |
| Euro Truck Simulator 2 | Steam, its Linux version | Plays |
| EVE Online | Steam or its own launcher | Plays |
| Star Trek Online | Steam | Starts, but mouse clicks don't register |

## Video calls we've tried

| Service | Result |
|---|---|
| Google Meet | Works in Jalousie, with video both ways |
| Microsoft Teams | In Jalousie, sound, chat and screen sharing, but no video. Teams for Linux, from Software, has everything. |
| Zoom, Webex | Not tried yet. Please tell us. |

## If a game won't start

1. Check its anti-cheat, above.
2. Look it up on `https://www.protondb.com`, where people share what worked.
3. In Steam, open the game's properties, then **Compatibility**, and choose another
   version of Proton.
4. Check it isn't on an NTFS drive.
5. Check your graphics card: `transom gpus` in Terminal says what's drawing the
   screen.

## Limits

- **Games that use DirectX 10, 11 or 12 need a graphics card with Vulkan.** Most made
  since about 2012 have it. Older DirectX 9 games run without.
- **gamescope as a Steam launch option doesn't work.**
- **A limited account can't play** games installed by Steam or Heroic.
- **Transom uses Proton as Steam supplies it.** If a game fails because of Proton
  itself, the fix has to come from there.
