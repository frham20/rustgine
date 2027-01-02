# AI generated Rust based DX12 engine

Rustgine is a terrain editor and renderer written in Rust on Direct3D 12, for Windows.

## Rendering

- **Deferred, physically based** lighting, in HDR (with a calibration screen) or SDR.
- **Terrain** tessellated on the GPU with continuous level of detail, on maps of 1 to 16 km, with up to 16 layers of ground that wear the materials of the Asset Library.
- **No draw distance:** mountains, hills, plains or a sea surround the map out to the horizon.
- **Sky and atmosphere:** a Sun that you place by its elevation and azimuth, with glow, bloom and rays, haze, god rays.
- **Clouds** in two layers at the height you choose, from cumulus to cumulonimbus and cirrus, with moving shadows.
- **Cascaded shadow maps** for the Sun.
- **Water:** lakes, rivers drawn and reshaped as curves, and sea with reflections, refraction, depth colour, waves, foam and the glitter of the Sun.
- **Vegetation:** large forests of the models of the library, with an undergrowth around the camera, drawn by the GPU, a tree editor that exports conifers, birches, maples and six kinds of shrubs as `.usdz`, and animated grass.
- **Finish:** tone mapping, vignette and film grain.
- **Upscaling:** AMD FSR, from native anti-aliasing to 3x (run `tools/fetch_fsr.ps1` once to get its DLLs).

A 16 km map takes about 4.5 to 6.5 ms of GPU time per frame on an RTX 3080.

## Editing

- **Generate** a landscape (high mountains, hills or plateau) from a seed, with erosion, rivers and lakes, and choose what lies beyond its edges.
- **Sculpt** with Raise / Dig (Shift digs), Smooth, Flatten and Noise brushes, with radius, strength and falloff.
- **Plant and erase** the models of the biomes with a brush.
- **Asset Library:** a second window where you make biomes and PBR materials, import textures (mip levels, GPU compression) and models with their materials and textures, sort them all into your own folders, and drag them into the scene.
- **Tree Editor:** a window of its own where you grow trees and shrubs, see them in a preview and export them.
- **Claude Code:** the editor has an [MCP server](docs/MCP.md), so that Claude can sculpt and generate terrain, change the sky and the ground, and make and import assets in the map that you watch.
- **Undo and redo**, and save and open maps (`.map.toml`, with the heights beside it).
- **Look around** with a fly camera, or an orbit camera around the selected entity, in lit, wireframe overlay or wireframe only mode.
- **Play:** drive a Jeep on the map (W, S, A, D, Space for the handbrake), with a suspension for each wheel and the mouse to look around, from behind or from the driver's seat (C). The trunks and rocks of the forest stop it, and its trees bring down an aircraft. An entity called `player` gives it its model, whose bones move.
- **Fly** a biplane (a Super Stearman 450): give its model the Biplane logic, then W/S for the throttle, A/D for the rudder and the mouse for roll and pitch, from behind or from the cockpit (C).
- **Fly** a helicopter (a Bell UH-1H "Huey"): give an entity the Huey logic, then tilt it with the mouse, set its power with W/S and turn its tail with A/D, from behind or from the cockpit (C).
- **Game logic:** write a logic in Rust, give it to an entity with a Logic component, and tune its parameters in the editor. The Jeep, the biplane and the Huey are three.
- **Tune** the atmosphere, clouds, water, grass and display while the scene runs (clouds, grass and god rays can be turned off), and turn on a depth of field with bokeh; the settings are kept between runs.

## Quick start

You need Windows, a Direct3D 12 GPU, a [Rust](https://rustup.rs) toolchain (1.100 or later) and the Windows SDK (the build uses its `dxc.exe` and `fxc.exe`; `DXC_PATH` can point to another `dxc.exe`).

```powershell
cargo run --release --locked
```

opens the editor, and

```powershell
cargo run --release --locked -- --runtime
```

starts a fly-through of the default map.

## Documentation

- [Developer documentation](docs/README.md): architecture, rendering, terrain, and how to add to them
- [Controls, command line and settings file](docs/EDITOR.md)
- [Features and their settings](docs/FEATURES.md)
- [Performance measurements](docs/PERFORMANCE.md)
- [Known issues](docs/KNOWN_ISSUES.md)

## Screenshots
<img width="3053" height="1671" alt="Rustgine  _  ground_tiling  _  main @ 1a3638d6 1_2_2027 12_54_34 AM" src="https://github.com/user-attachments/assets/64578028-18b0-4782-a9ba-e5475083829d" />
<img width="3053" height="1671" alt="Rustgine  _  ground_tiling  _  main @ 1a3638d6 1_2_2027 12_54_02 AM" src="https://github.com/user-attachments/assets/f05f95e1-2814-4e89-8459-d66f392fd968" />
<img width="3053" height="1671" alt="Rustgine  _  ground_tiling  _  main @ 1a3638d6 1_2_2027 12_54_53 AM" src="https://github.com/user-attachments/assets/6cefe605-4f00-4d92-9842-b0c680b8c122" />
<img width="3053" height="1671" alt="Rustgine  _  ground_tiling  _  main @ 1a3638d6 1_2_2027 12_55_03 AM" src="https://github.com/user-attachments/assets/fe003596-a2b5-4393-a3c8-2e7dd90d4446" />
<img width="3053" height="1671" alt="Rustgine  _  ground_tiling  _  main @ 1a3638d6 1_2_2027 12_56_37 AM" src="https://github.com/user-attachments/assets/3aae84f9-cdad-4eff-8931-011849e6398b" />
<img width="2880" height="1559" alt="Rustgine  _  ground_tiling  _  main @ a07d2a7d 1_1_2027 10_55_45 PM" src="https://github.com/user-attachments/assets/53c9ba63-cd68-4184-9d1c-0bb20f24a5a5" />


## MCP Server Test
Reference Picture
<img width="2000" height="1333" alt="image" src="https://github.com/user-attachments/assets/da6bef1e-d3a3-4caf-91e2-b3c139e2949e" />
Result (Opus 5.6 Medium, Blender MCP + Free for use textures)
<img width="2560" height="1417" alt="Rustgine  _  Terrain editor 12_25_2026 10_59_26 PM" src="https://github.com/user-attachments/assets/5e228de0-d159-4fcb-ac6d-2a6c88ec97d1" />

## Old Screenshots
<img width="2560" height="1417" alt="Rustgine  _  Terrain editor 12_31_2026 12_08_10 AM" src="https://github.com/user-attachments/assets/79223ff1-5c00-4002-a6d7-6dcac35b8958" />
<img width="2560" height="1417" alt="Rustgine  _  Terrain editor 12_31_2026 12_08_48 AM" src="https://github.com/user-attachments/assets/756ec90c-6905-46f2-9ad1-5e69f54a86ee" />
<img width="2560" height="1417" alt="Rustgine  _  Terrain editor 12_27_2026 7_49_38 PM" src="https://github.com/user-attachments/assets/c1771c1b-0edd-44ad-a7fc-397f2b18b1ec" />
<img width="2941" height="1680" alt="Rustgine  _  Terrain editor 12_26_2026 10_33_52 PM" src="https://github.com/user-attachments/assets/5b7c82a2-cd65-4b17-98e9-6fcb86c992fb" />
<img width="2941" height="1680" alt="Rustgine  _  Terrain editor 12_26_2026 10_32_12 PM" src="https://github.com/user-attachments/assets/1be35f27-a1ee-420a-98af-2c8844debee5" />
<img width="2941" height="1680" alt="Rustgine  _  Terrain editor 12_26_2026 10_30_33 PM" src="https://github.com/user-attachments/assets/65c6f91f-e123-4883-a015-dd9fba2e0f30" />
<img width="2560" height="1417" alt="Rustgine  _  Terrain editor 12_25_2026 10_46_22 PM" src="https://github.com/user-attachments/assets/bd0e6ffe-8239-42eb-a24f-38481e09eba6" />
<img width="2560" height="1417" alt="Rustgine  _  Terrain editor 12_25_2026 10_52_55 PM" src="https://github.com/user-attachments/assets/76a701ce-334a-4660-8696-38ebda443034" />
<img width="2816" height="1578" alt="Rustgine  _  Terrain editor 12_24_2026 10_54_10 AM" src="https://github.com/user-attachments/assets/1596435b-7c85-4aaf-8569-a539dfc39955" />
<img width="2816" height="1578" alt="Rustgine  _  Terrain editor 12_24_2026 12_42_29 AM" src="https://github.com/user-attachments/assets/b7d25aa8-4d11-4ac6-a111-be75b9627508" />
<img width="3840" height="2078" alt="Rustgine  _  Terrain editor 12_23_2026 11_53_18 PM" src="https://github.com/user-attachments/assets/2d93c3a8-c0e0-496c-97fa-e871bafde190" />
<img width="2459" height="1430" alt="Rustgine  _  Terrain editor 12_23_2026 9_56_22 PM" src="https://github.com/user-attachments/assets/753f2dac-f76c-4367-b05d-5f44e672a711" />
<img width="2459" height="1430" alt="Rustgine  _  Terrain editor 12_23_2026 9_57_13 PM" src="https://github.com/user-attachments/assets/b0332269-b08d-4ff4-8210-469485273a53" />
<img width="2722" height="1462" alt="Rustgine  _  Terrain editor 12_23_2026 5_20_13 PM" src="https://github.com/user-attachments/assets/e245e647-b5bc-4c77-b7cb-c13d3cce7c3e" />
<img width="1699" height="949" alt="Rustgine  _  Terrain editor 12_22_2026 7_31_28 PM" src="https://github.com/user-attachments/assets/71d86331-2d10-4b80-9254-f61b7918bf43" />
<img width="2550" height="1426" alt="Rustgine  _  Terrain editor 12_18_2026 4_24_22 PM" src="https://github.com/user-attachments/assets/bd9869fb-5284-41ed-abb2-0d684439c7f4" />
<img width="2550" height="1426" alt="Rustgine  _  Terrain editor 12_18_2026 4_23_10 PM" src="https://github.com/user-attachments/assets/a648f3ed-b261-420d-8c14-be7972d957bd" />
<img width="2637" height="1567" alt="Rustgine  _  Terrain editor 12_16_2026 5_33_00 PM" src="https://github.com/user-attachments/assets/da2e1236-7edc-4df8-b27c-cbbbb6b8b2d8" />
<img width="2637" height="1567" alt="Rustgine  _  Terrain editor 12_16_2026 5_36_30 PM" src="https://github.com/user-attachments/assets/d5d0c190-f1c6-42bc-8ba9-6f1ba55e98ff" />
<img width="2968" height="1609" alt="Rustgine  _  Terrain editor 12_16_2026 4_09_29 PM" src="https://github.com/user-attachments/assets/acc2c635-2842-43a2-ba0b-a6cd10ac86b1" />
<img width="2968" height="1609" alt="Rustgine  _  Terrain editor 12_16_2026 4_03_54 PM" src="https://github.com/user-attachments/assets/1b4d87a6-d59b-4d58-b9bc-0f6df62b9d5c" />
<img width="2638" height="1609" alt="Rustgine  _  Terrain editor 12_16_2026 10_46_44 AM" src="https://github.com/user-attachments/assets/e7d9d5f0-da40-4296-a5c1-ee65f58b7b72" />
<img width="1268" height="781" alt="image" src="https://github.com/user-attachments/assets/188aa959-4a7a-4e1e-bae3-06fa935b4ce3" />
<img width="959" height="620" alt="image" src="https://github.com/user-attachments/assets/2a5f15e4-466d-460e-8f30-eaed3183c2b3" />
<img width="1352" height="851" alt="image" src="https://github.com/user-attachments/assets/b674f046-298e-4db3-aa3f-f201bc1e2e59" />
<img width="1110" height="702" alt="image" src="https://github.com/user-attachments/assets/3f567091-91cd-4084-96ff-e9e7df1332a1" />
<img width="1272" height="800" alt="image" src="https://github.com/user-attachments/assets/fe949310-a115-490a-8bd5-9b7ee915588d" />
<img width="638" height="360" alt="image" src="https://github.com/user-attachments/assets/01488493-b052-4a34-be4b-ccd731965ec7" />
<img width="1131" height="689" alt="image" src="https://github.com/user-attachments/assets/28d1b891-58cb-42ab-abfd-0848413ffd9e" />
<img width="833" height="520" alt="image" src="https://github.com/user-attachments/assets/8edefe45-0260-4e7a-9c90-75b8007a7dc0" />
<img width="1072" height="701" alt="image" src="https://github.com/user-attachments/assets/249ae336-7bec-4b64-9b10-67cf006ec8ca" />
<img width="1070" height="694" alt="image" src="https://github.com/user-attachments/assets/7c03f63f-f506-452f-9c26-5cf4cafc6e6b" />
<img width="1147" height="740" alt="image" src="https://github.com/user-attachments/assets/826e93c7-ec46-45fc-9b6f-7978cfa6c9db" />
<img width="953" height="545" alt="image" src="https://github.com/user-attachments/assets/e8ce5d20-c11c-4f65-91d7-23fbd17ea8dd" />
<img width="959" height="545" alt="image" src="https://github.com/user-attachments/assets/e268b9a3-c51a-4b91-b221-4cddfba50b9b" />
<img width="953" height="542" alt="image" src="https://github.com/user-attachments/assets/161ec109-cf65-468b-b547-4bc153508336" />
<img width="956" height="548" alt="image" src="https://github.com/user-attachments/assets/0b48c2d6-8e80-4f4c-a90e-a5ba550fefb4" />
<img width="958" height="549" alt="image" src="https://github.com/user-attachments/assets/2bee0193-34bc-4738-ab9b-cc9dd2b0e03e" />
<img width="960" height="545" alt="image" src="https://github.com/user-attachments/assets/8cfd1ece-3d0e-490c-9a49-a1f9191ff93d" />
<img width="956" height="544" alt="image" src="https://github.com/user-attachments/assets/23da88df-2011-4b72-a015-dfa2f6991fa0" />
