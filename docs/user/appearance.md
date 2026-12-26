# Appearance and reading

## Reading

Long transcripts should be calm to read. **Settings → Reading** changes how the transcript and notes look:

- The font, including OpenDyslexic and Atkinson Hyperlegible.
- Text size.
- Line spacing.
- Line width.

A theme never changes these.

## Layout

On Linux Wayland, the title bar and task switcher use Stenna's app icon.

<img src="https://github.com/EdenEast/stenna/raw/media/screenshots/phone.png" alt="A meeting on a phone, in the dark theme." width="260">

- The buttons at the top corners hide the side panels.
- Drag the right panel's edge to resize it. You can also focus the divider and use the arrow keys.
- Move **Transcript** or **Speakers** to the other side by dragging its header, or with its **⋯** menu.
- On a phone, swipe to move between the meeting list, the meeting and the side panel, one at a time.

## Themes

![A meeting in the dark theme.](https://github.com/EdenEast/stenna/raw/media/screenshots/meeting-dark.png)

**Settings → Appearance** picks light, dark or match system. It also sets an **Accent colour**, and whether to **Colour speaker names**.

You choose a theme for light and a theme for dark. They can be the same theme or two different ones.

- **Light theme** is used while Stenna is light.
- **Dark theme** is used while Stenna is dark.
- Each list shows only themes that have a version for it. A dark-only theme is not in the light list.
- The lists start with Default only.
- Choose **Browse** to see every built-in theme.
- **+** adds a theme to your lists. The tick takes it out again.
- **Use this theme** also adds it. It becomes your light theme, your dark theme, or both, for each version it has.
- Your own themes are always in the lists.

### Make your own theme

Your own themes and CSS snippets are desktop only.

Themes work as they do in Obsidian. Each theme is a folder with a `theme.css` file.

Your own themes are in the `themes` folder inside your [data folder](privacy-and-data.md#where-your-data-lives). The folder button in **Settings → Appearance** opens it.

1. Choose **Browse**, open a theme, and choose **Make a copy to edit**.
2. Change `theme.css` in any text editor and save it.
3. Go back to Stenna. It reads the file again when you return to its window.

A theme sets variables for light and dark. Leave out any you do not want to change:

```css
.theme-light { --background-primary: #fbf7ef; --text-accent: #1d5f6b; }
.theme-dark { --background-primary: #1b211e; --text-accent: #d4ec7a; }
```

- [default.css](https://github.com/EdenEast/stenna/blob/main/crates/stenna/src/themes/default.css) lists every variable.
- The names follow Obsidian's, so you can paste colours from an Obsidian theme that sets them. A full Obsidian theme will not work unchanged.
- A theme can hold any CSS. Stenna's class names may change between versions, but the variables will not.
- A `manifest.json` beside it may name the `author`.
- A theme with the same name as a built-in one replaces it, except Default.

### CSS snippets

A CSS snippet is one `.css` file in the `snippets` folder. Turn it on under **CSS snippets**. It goes on top of any theme.

To change a variable in a snippet, set it under `.theme-light, .theme-dark`. A rule on `body` is weaker than a theme.

### If your CSS hides something

On a computer, choose **Reset appearance** in the tray menu, or run `stenna reset-appearance`. This works whether or not Stenna is open. It turns your CSS off and keeps your files.
