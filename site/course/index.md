---
title: "Clorraine Amiga Developer: Zero to Hero"
description: "Coming soon: a hands-on Amiga development course covering graphics, games, Paula audio, Intuition, Workbench, BOOPSI, and systems programming with Clorraine."
---

# Clorraine Amiga Developer: Zero to Hero

<Badge type="info" text="Coming soon" />

Build a Copper skyline, write a game with Paula sound, or make an image editor
that feels at home on Workbench. Along the way, learn how the Amiga draws a
frame, plays a sample, and passes a message between applications.

The course is for programmers who know at least one language and are new to
Amiga development. The examples and labs use Clorraine. You'll also read
68000 instructions in the debugger to see what the machine is doing. The
curriculum below is planned. Lessons will appear here as each one is verified.

<DocFigure
  src="/screenshots/first-light.webp"
  alt="A low-resolution Amiga landscape with a lighthouse, a dithered sunrise, and a reflection on the sea."
  caption="First Light is already playable. The course will teach the bitplanes, palette, and blitter techniques behind scenes like this one."
/>

## Choose what to build

Start with the common foundations, then follow the lessons that lead to a
project you want to make. All three paths start with lessons 1–18.

| Path | Capstone | Try now |
|---|---|---|
| Graphics and demos | An original Amiga scene with raster effects and smooth, measured motion | Play [First Light](/examples/first-light) or [Boing: Neon Horizon](/examples/graphics) |
| Games and audio | A playable Amiga game with controls, scoring, restart, and original sound | Play [Prism](/examples/prism) |
| AmigaOS apps and systems | A Workbench Palette Inspector that opens, edits, and saves ILBM images | See the [Clorraine Studio Workbench capture](/examples/gui) |

- **Graphics and demos:** Take 19–32 for the raster and motion, 41–47 for
  sound, 80–94 for chipset techniques, and 95–98 to ship your demo.
- **Games and audio:** Take 19–38 for graphics and game mechanics, 40–47
  for replays and sound, then 95–97 and 99. Take 48–55 before the optional
  windowed-game lesson (39). Add lesson 70 after 37 to save the high score
  between runs.
- **AmigaOS apps and systems:** Start with Intuition (48–55) and the DOS,
  Exec, and device labs (70–77). Build the Workbench app (56–61), connect
  its event sources (78), then add automation and BOOPSI controls (62–69).
  Take the native library lab (79), then 95–97 and 100 to ship the inspector.

## How the lessons will work

Each practical lesson will give you Clorraine source to build, the intended
Amiga model and OS version, the result to look or listen for, and an exercise
that changes the program. When a planned lab needs Clorraine support that
isn't available yet, we'll test and resolve the gap before publishing the lab.

Selected demos will run in Copperline. Where live playback is unsuitable, an
FS-UAE capture will show the expected result, with a frame sequence or sound
excerpt when it helps. Browser demos using AROS and runs with licensed
Kickstart or Workbench media will be labelled separately. You can read the
lessons without a ROM; some hands-on labs will need your own licensed media.

The first edition will document and test the learner setup on Linux x86_64.
The course is planned around an A500/OCS/Kickstart 1.3 baseline. The
[starter project available today](/guide/quick-start#your-first-project)
runs on an A1200 with Kickstart 3.1. Workbench labs will need a separately
booted Workbench setup with your licensed media; the
[default emulator command](/amiga/emulator) boots straight into the program.

The lessons introduce ECS, AGA, and later AmigaOS releases where needed.
Private BOOPSI classes, AmigaOS library authoring, and eight-plane AGA
displays with full-precision palettes are planned labs that need further
support or target testing.

## Full curriculum

### 1. Start here

1. Play a Clorraine program in the browser.
2. Set up Clorraine and a local Amiga emulator.
3. Change a visual detail, rebuild the program, and boot it.
4. Inspect your first frame in an emulator debugger.

### 2. The Amiga and Clorraine

5. Meet the CPU and custom chips: Agnus, Denise, and Paula.
6. Read 68000 registers and follow addressing modes in a debugger.
7. Decode big-endian data and spot an alignment problem.
8. Follow a stack frame, a subroutine call, and a Hunk executable.
9. Organise Clorraine code with types and modules.
10. Model ownership, borrowing, and resource handles.
11. Trace a call from Clorraine into an AmigaOS library in the debugger.

### 3. Pixels and artwork

12. Open a screen and draw your first picture.
13. Draw a silhouette in one bitplane.
14. Combine bitplanes and give their indices a palette.
15. Paint and dither an original image.
16. Work with row stride, masks, and clipping.
17. Decode IFF/ILBM and ByteRun1 data.
18. Package your art and fit it into a Chip RAM budget.

### 4. Copper, blitter, and the beam

19. Follow the raster beam and find the vertical blank.
20. Build a Copper list and inspect its `WAIT` and `MOVE` instructions.
21. Colour the sky a scanline at a time.
22. Copy a bitmap with the blitter.
23. Shift, mask, and clip a blitter object.
24. Draw into a hidden buffer and flip at the right time.
25. Measure a frame and diagnose flicker or tearing.

### 5. Sprites, controls, and scrolling

26. Read joystick, mouse, and keyboard input.
27. Move a hardware sprite.
28. Attach sprites and detect collisions.
29. Compare hardware sprites with blitter objects.
30. Build a playfield from a tile map.
31. Scroll with coarse steps and fine hardware offsets.
32. Draw two playfields moving at different speeds.

### 6. Build a complete game

33. Separate input, simulation, and drawing.
34. Use fixed-point movement on a 68000.
35. Resolve collisions and test edge cases.
36. Add title, play, pause, and restart states.
37. Draw a score display and track a high score.
38. Build levels and add enemy behaviour.
39. Make a windowed version that cooperates with AmigaOS.
40. Replay a recorded input sequence and diagnose a gameplay bug.

### 7. Paula, samples, and tracker music

41. Generate a signed 8-bit sound sample.
42. Turn a sample period into a pitch.
43. Play and stop sound through `audio.device`.
44. Assign Paula channels and give sound effects priorities.
45. Compose an original ProTracker module.
46. Play tracker music alongside game effects.
47. Check pitch, timing, and buffer cleanup on PAL and NTSC.

### 8. Build native Intuition apps

48. Open a classic Intuition screen and window.
49. Read and reply to IDCMP window events.
50. Draw with a `RastPort` and use layers to clip drawing.
51. Keep a window correct after exposure and resize.
52. Lay out text with Topaz, disk fonts, and a fallback.
53. Add buttons, numeric input, and text fields.
54. Add menus, keyboard shortcuts, and requesters.
55. Recover from a failed startup and close cleanly.

### 9. Build for Workbench

56. Open a window on Workbench's public screen.
57. Use GadTools controls with the user's fonts and colours.
58. Open a file with an ASL requester.
59. Launch from a project icon and read ToolTypes.
60. Open files dropped onto an AppWindow.
61. Change an ILBM palette, save it, and reopen the image.
62. Automate the inspector from an external ARexx script.

### 10. BOOPSI and custom controls

63. Understand BOOPSI objects, classes, and inheritance.
64. Set and read attributes through tag lists.
65. Drive a live numeric `strgclass` gadget from the keyboard.
66. Follow notifications, methods, and the dispatcher.
67. Define the attributes and methods for a private palette-swatch class.
68. Build and register the palette-swatch class in Clorraine.
69. Test independent instances, superclass calls, and teardown.

### 11. AmigaDOS, Exec, and devices

These labs use AmigaOS. You'll also see which services are available when
building for [freestanding development](/amiga/profiles#freestanding).

70. Work with AmigaDOS paths, locks, and file errors; save a high score.
71. Scan a drawer and build a batch asset inspector.
72. Open a library at the version your program needs.
73. Pass an Exec message and reclaim the reply.
74. Combine signals and drain message queues.
75. Compare an Exec task with a DOS process.
76. Open a device and issue an I/O request.
77. Cancel asynchronous I/O and collect its completion.
78. Wait for window events, Workbench messages, and a timer in one loop.
79. Build a small AmigaOS library in Clorraine and call it from a Clorraine app.

### 12. OCS, ECS, AGA, and RTG

80. Port a PAL lesson to NTSC and compare timing.
81. Demonstrate an ECS display feature with an OCS comparison.
82. Open an eight-plane native AGA display.
83. Show the colour difference a full-precision AGA palette makes.
84. Compare 68000 and 68020 builds.
85. Draw a chunky Picasso96 screen on a named RTG setup.
86. Build a compatibility matrix and test your fallback paths.

### 13. Classic effects workshop

87. Take and restore display ownership and DMA state.
88. Install and remove an interrupt handler without disrupting other code.
89. Animate a scene by cycling its palette.
90. Compare Extra Half-Brite and Hold-And-Modify modes.
91. Convert chunky pixels into bitplanes.
92. Build an animated starfield.
93. Draw a perspective floor with lookup tables and raster effects.
94. Sequence a demo to an original piece of tracker music.

### 14. Package and ship

95. Measure and prepare a release build.
96. Package an original bootable disk or Workbench application.
97. Verify your package in an emulator and, where available, on hardware.
98. **Graphics capstone:** ship an original Amiga demo and explain its frame budget.
99. **Games capstone:** ship a playable game with original art and sound.
100. **Apps capstone:** ship the Workbench Palette Inspector with a tested edit-and-save workflow.

## Get a head start

- [Install Clorraine](/guide/quick-start) and build the starter project.
- Read the Clorraine source for
  [First Light](https://github.com/OpenLorraine/clorraine/blob/main/examples/amiga/first-light.clo),
  [Prism](https://github.com/OpenLorraine/clorraine/blob/main/examples/amiga/prism.clo), or
  [Clorraine Studio](https://github.com/OpenLorraine/clorraine/blob/main/examples/amiga/gui-showcase.clo).
- [See the Amiga profiles](/amiga/profiles) and the [current SDK coverage](/amiga/sdk-coverage).
