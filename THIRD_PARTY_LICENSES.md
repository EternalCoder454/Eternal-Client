# Third-Party Licenses

## Inspirateur/binary-greedy-meshing

This project includes portions of code taken and modified from binary-greedy-meshing.

Source: <https://github.com/Inspirateur/binary-greedy-meshing>

License: MIT

Copyright (c) 2024 Teo Orthlieb

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

## ash-rs/ash

This project includes portions of code taken from the Ash project.

Source: <https://github.com/ash-rs/ash>

License: MIT 

Copyright (c) 2016 ASH

Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.

## Traverse-Research/gpu-allocator

This project includes `pomme-gpu-allocator`, a modified port of gpu-allocator
adapted for use with the pyronyx Vulkan bindings.

Source: <https://github.com/Traverse-Research/gpu-allocator>

License: MIT 

Copyright (c) 2021 Traverse Research B.V.
Copyright (c) 2026 Arsenii Nepeyvoda (arse09)

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

## Steel-Foundation/SteelMC

`pomme-singleplayer` links SteelMC, vendored as the `third_party/SteelMC`
submodule, to run singleplayer worlds inside the client. Because SteelMC is
AGPL-3.0-or-later, `pomme-singleplayer` is too; GPLv3 section 13 permits the
combination with the GPL-3.0-or-later client. Builds with
`--no-default-features` do not include it.

Source: <https://github.com/Steel-Foundation/SteelMC>

License: AGPL-3.0-or-later. Full text at
[SteelMC/LICENSE](https://github.com/Steel-Foundation/SteelMC/blob/88e6e2599f939060577eea248aece80ae82b10d4/LICENSE)
(the submodule's pinned commit).

## kcat/openal-soft

Release binaries embed, and the `just client-dev` / `client-build` /
`client-release` recipes stage next to dev binaries, the unmodified OpenAL Soft
native library shipped with Minecraft 26.2's LWJGL natives. A release unpacks
it with its licence and notice into Pomme's data folder (`natives/`) to load
it, and loads a build placed next to its executable instead. The LWJGL release,
jar member and checksum are recorded in
`pomme-client/third-party/openal-natives.txt`.

Source: <https://github.com/kcat/openal-soft>

License: GNU Library General Public License version 2. Full text at
[pomme-client/third-party/OpenAL-Soft-LICENSE.txt](./pomme-client/third-party/OpenAL-Soft-LICENSE.txt),
with the bundling notice in
[pomme-client/third-party/OpenAL-Soft-NOTICE.txt](./pomme-client/third-party/OpenAL-Soft-NOTICE.txt).

## KhronosGroup/MoltenVK and KhronosGroup/Vulkan-Loader

macOS releases bundle the unmodified MoltenVK library (`libMoltenVK.dylib`, its
`MoltenVK_icd.json`) and Vulkan loader (`libvulkan.1.dylib`) from the Vulkan
SDK, since macOS has no system Vulkan.

Source: <https://github.com/KhronosGroup/MoltenVK>,
<https://github.com/KhronosGroup/Vulkan-Loader>

License: Apache-2.0 (the loader's few other files are under more permissive
licenses, as its `LICENSE.txt` notes).

## AppImage/type2-runtime

Linux AppImages start through the unmodified AppImage type 2 runtime, which
statically links its FUSE and SquashFS dependencies under their own licenses.

Source: <https://github.com/AppImage/type2-runtime>

License: MIT.

## azalea-rs/azalea

`pomme-block`'s `BlockState`, a block state id, began as azalea-block's type of
the same name. The crate is distributed under Pomme's own licence, with
azalea's notice kept below for the code that came from it. No azalea crate is a
dependency.

Source: <https://github.com/azalea-rs/azalea>

License: MIT

Copyright (c) 2022 mat

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

## lucide-icons/lucide

The launcher's settings button draws Lucide's `settings` icon, unmodified, as
`eternal-launcher/assets/icons/gear.svg`.

Source: <https://github.com/lucide-icons/lucide/blob/0a0c8aa7e78523cfafd1770ec5983febd07e2bc8/icons/settings.svg>

License: ISC

Copyright (c) 2026 Lucide Icons and Contributors

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

## JulietaUla/Montserrat

The launcher embeds the unmodified Montserrat SemiBold font
(`eternal-launcher/assets/fonts/Montserrat-SemiBold.ttf`, version 9.000) for
its logo, its main button and its headings.

Source: <https://github.com/JulietaUla/Montserrat/blob/555facfb2a18c72c3c0380f0d9c0f060453a9058/fonts/ttf/Montserrat-SemiBold.ttf>

License: SIL Open Font License 1.1. Copyright 2024 The Montserrat.Git Project
Authors (https://github.com/JulietaUla/Montserrat.git). Full text at
[eternal-launcher/assets/fonts/Montserrat-OFL.txt](./eternal-launcher/assets/fonts/Montserrat-OFL.txt).

## googlefonts/opensans

The launcher embeds Open Sans Medium
(`eternal-launcher/assets/fonts/OpenSans-Medium.ttf`), a static instance of the
official variable font, for its body text.

Source: <https://github.com/googlefonts/opensans>

License: SIL Open Font License 1.1. Full text at
[eternal-launcher/assets/fonts/OpenSans-OFL.txt](./eternal-launcher/assets/fonts/OpenSans-OFL.txt).

## JetBrains/JetBrainsMono

The launcher embeds the unmodified JetBrains Mono Regular and Bold fonts
(`eternal-launcher/assets/fonts/JetBrainsMono-Regular.otf` and
`eternal-launcher/assets/fonts/JetBrainsMono-Bold.otf`, version 2.304) for its
game log.

Source: <https://github.com/JetBrains/JetBrainsMono>

License: SIL Open Font License 1.1. Copyright 2020 The JetBrains Mono Project
Authors (https://github.com/JetBrains/JetBrainsMono). Full text at
[eternal-launcher/assets/fonts/JetBrainsMono-OFL.txt](./eternal-launcher/assets/fonts/JetBrainsMono-OFL.txt).

## GPUOpen-Effects/FidelityFX-CAS

Upscale Sharpening (Video Settings > Quality, `pomme-client/src/renderer/shaders/world_upscale.frag`)
is our own GLSL implementation of AMD FidelityFX Contrast Adaptive Sharpening,
written from the published algorithm.

Source: <https://github.com/GPUOpen-Effects/FidelityFX-CAS>

License: MIT.

Copyright (c) 2019 Advanced Micro Devices, Inc. All rights reserved.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
