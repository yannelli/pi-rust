# Changelog

All notable changes to pi-rust are documented here. The major and minor version match the upstream pi release that pi-rust has parity with. The patch version counts pi-rust releases.

## [1.4.7] - 2026-12-30

### Added

- **coding-agent:** complete built-in command arguments ([edc20de](https://github.com/yannelli/pi-rust/commit/edc20de31f4f50ad442baca3b616c9cdb9f7a8be))

### Fixed

- **packages:** build cargo extensions under the agent dir ([6d0880e](https://github.com/yannelli/pi-rust/commit/6d0880eba2b751744bdfc167465677d490b8f216))
- **extensions:** refresh completions in custom editors ([19d0629](https://github.com/yannelli/pi-rust/commit/19d0629fe8fa431dac195c38a280a730f616d7cf))
- **tui:** refresh completions on every edit ([ed382df](https://github.com/yannelli/pi-rust/commit/ed382df4a86165039a7630a0a6a99fc040f42716))
- **bench:** wait on session pids only ([6f058f2](https://github.com/yannelli/pi-rust/commit/6f058f2c220112b6807a53d26a7653f0301db466))

## [1.4.6] - 2026-12-30

### Added

- **coding-agent:** add release channel setting ([c768dc7](https://github.com/yannelli/pi-rust/commit/c768dc77fac0485df91892d202a5a757d4c4c422))

## [1.4.5] - 2026-12-30

### Added

- **packages:** build native git extensions ([97df818](https://github.com/yannelli/pi-rust/commit/97df818784da3f70698f9554dc5a92d0490e7f06))
- **marketplace:** show extension source repository ([5385b33](https://github.com/yannelli/pi-rust/commit/5385b33c84283f399550e41ecaccb7864873f9bb))

### Changed

- **extensions:** reuse bound theme methods ([d1d8ae7](https://github.com/yannelli/pi-rust/commit/d1d8ae78ce15291ee1f8c08a7478d289697fed52))
- **extensions:** copy the theme only after it changes ([7b295fe](https://github.com/yannelli/pi-rust/commit/7b295fe54ec486976244f29fc8189e199327ce1c))

### Fixed

- **coding-agent:** load appearance.json at startup ([7a5dc9a](https://github.com/yannelli/pi-rust/commit/7a5dc9a3ef55e5ba77d45291e64d0931146f9e4e))

## [1.4.4] - 2026-12-30

### Added

- **extensions:** add ui.setHeader for native extensions ([af2a24a](https://github.com/yannelli/pi-rust/commit/af2a24ae96cbcd579ad6d77f4ede45f21845c762))

### Fixed

- **extensions:** run ctx.reload() through the interactive reload ([1c32542](https://github.com/yannelli/pi-rust/commit/1c32542d4de84edfcefdd6d31de383a842622945))
- **extensions:** keep extension headers in step with expansion and the theme ([5f29411](https://github.com/yannelli/pi-rust/commit/5f29411e1c0731228bef19377827104cff1598b1))
- **coding-agent:** hide the startup help line when showHints is false ([2e1a2e3](https://github.com/yannelli/pi-rust/commit/2e1a2e3c3940c2de6d6a1b4679156d00982773fd))

## [1.4.3] - 2026-12-30

### Added

- **coding-agent:** add appearance config for logo and header ([f936a82](https://github.com/yannelli/pi-rust/commit/f936a825ef62e896e3f7989f6992fb069502ba13))

### Fixed

- **parity:** track agent config files and allowlist appearance.json ([1a6678d](https://github.com/yannelli/pi-rust/commit/1a6678d3cac67f461b7c81dabf3e96660ecb711e))
- **coding-agent:** harden appearance config validation and header handling ([4ac8d58](https://github.com/yannelli/pi-rust/commit/4ac8d58fa221013d7548c283c00f6971e87fdd8a))

## [1.4.2] - 2026-12-29

### Fixed

- **acp:** read terminal output before reporting exit ([7620707](https://github.com/yannelli/pi-rust/commit/7620707a89dcef65595931e031205f6449beaf4f))

## [1.4.1] - 2026-12-29

### Fixed

- **release:** enforce upstream patch floor ([93e125e](https://github.com/yannelli/pi-rust/commit/93e125e4aa7a95a799342486e08bb727b0c81d97))
- **extensions:** recheck trusted extension runtime ([bbcb378](https://github.com/yannelli/pi-rust/commit/bbcb3782484b16d92fe3d457f5bcdceae67b557c))

## [1.4.0] - 2026-12-29

### Added

- **release:** align versions with upstream pi ([097fcde](https://github.com/yannelli/pi-rust/commit/097fcde3b0a85129fba52e440c47dc3c3eca3541))

## [0.13.48] - 2026-12-29

### Fixed

- **extensions:** stay on QuickJS when Node misses every engine range ([737aa02](https://github.com/yannelli/pi-rust/commit/737aa0234e8a2f6a60ccc9acb436d5d2522843f5))

## [0.13.47] - 2026-12-29

### Fixed

- **extensions:** renew the global theme on change ([d342255](https://github.com/yannelli/pi-rust/commit/d3422554d332141a9d059d5a481fcb0d4c850df3))
- **extensions:** bind global theme methods ([628ab83](https://github.com/yannelli/pi-rust/commit/628ab8363fd3743a8106076ab54dcce87ad6baca))
- **extensions:** set the global theme symbols ([5fba056](https://github.com/yannelli/pi-rust/commit/5fba05636261d62abf07ca01a7bc63ee842b05c5))

## [0.13.46] - 2026-12-29

### Fixed

- **chord:** preserve early startup controls ([0e1a92c](https://github.com/yannelli/pi-rust/commit/0e1a92c4d8388cc612bbd597602d34080f1a0d19))

## [0.13.45] - 2026-12-29

### Changed

- **coding-agent:** apply SDK argument edits ([f74aaf7](https://github.com/yannelli/pi-rust/commit/f74aaf7f633caf7d18695518bc98441dbbfbe4f6))
- **ai:** share streamed argument edits ([6d0d10e](https://github.com/yannelli/pi-rust/commit/6d0d10e81667568dce6cbed98e7f3d427125071f))

## [0.13.44] - 2026-12-29

### Added

- **extensions:** detect newer Node engines ([ead74ce](https://github.com/yannelli/pi-rust/commit/ead74ce87e686c96c114a4b3a5c4d6ab03c85927))
- **js:** support synchronous module hooks ([6772506](https://github.com/yannelli/pi-rust/commit/6772506c7ddb6558a8672183fa612791052f8666))

### Fixed

- **bench:** omit logged request URLs ([b89883f](https://github.com/yannelli/pi-rust/commit/b89883fd478ff2fb9d7c78a7c34b4ea1a71da759))
- **bench:** validate synchronized replay results ([0f02ed7](https://github.com/yannelli/pi-rust/commit/0f02ed76ed8d499cbe31457f09b7d55107b6621e))
- **js:** preserve implicit JSON imports ([cf0ae65](https://github.com/yannelli/pi-rust/commit/cf0ae65c6e678b7500076555dd43e4156a5625c6))
- **extensions:** limit automatic Node selection ([80ae336](https://github.com/yannelli/pi-rust/commit/80ae336f650da2c274ef80a6311d0b4dc67413e4))
- **coding-agent:** bound print replies to prompts ([21a3d7b](https://github.com/yannelli/pi-rust/commit/21a3d7bb0ce61f2467caa32185b9a41bfffc7620))
- **js:** restore native module loading ([f097cae](https://github.com/yannelli/pi-rust/commit/f097caec65c64ec055e3f67a5fbe49d707164c4e))
- **bench:** retain session exit statuses ([c485642](https://github.com/yannelli/pi-rust/commit/c4856428f1ca6035cdefcb252e733bc300373811))
- **cli:** print replies before extension notes ([c784759](https://github.com/yannelli/pi-rust/commit/c78475975950bb395646d7d6b2c7de316a987773))
- **env:** stage large remote overwrites (upstream 011a543e5) ([e1f7bab](https://github.com/yannelli/pi-rust/commit/e1f7babb0fa3b59968fbf4fe6905598bfca8ff57))

## [0.13.43] - 2026-12-29

### Fixed

- **coding-agent:** send tool argument changes per delta and normalize legacy checkpoints ([1ee3867](https://github.com/yannelli/pi-rust/commit/1ee38674e4db57af8f5d8a25d0408e1eb36dfb58))
- **coding-agent:** mirror SDK streaming message from deltas instead of full snapshots ([b5627fc](https://github.com/yannelli/pi-rust/commit/b5627fc18f23af17ef513ca5b35f42e5387739ea))
- **coding-agent:** carry the cumulative message on SDK message_update events ([afce8aa](https://github.com/yannelli/pi-rust/commit/afce8aa8df5c48257715c70a50b90f5464653270))
- **coding-agent:** store compaction checkpoints with their system role ([67adb22](https://github.com/yannelli/pi-rust/commit/67adb22bb42195a742bf9c34c52ddf8ae66d72ce))

## [0.13.42] - 2026-12-29

### Fixed

- **extensions:** report tools and flags two extensions register ([06d7d19](https://github.com/yannelli/pi-rust/commit/06d7d190a2046feaa8988bcaacd899fad62120ef))

## [0.13.41] - 2026-12-28

### Fixed

- **pi-js:** load node:sqlite without a warning ([e892294](https://github.com/yannelli/pi-rust/commit/e8922945ad17fb3cebaa2cf32588b5080af47c97))

## [0.13.40] - 2026-12-28

### Fixed

- **agent-session:** run /mcp before the prompt preflight guard ([e76a987](https://github.com/yannelli/pi-rust/commit/e76a9873fcf3a6b8115b88352d77c4d7b03f832d))

## [0.13.39] - 2026-12-28

### Fixed

- **bench:** protect session recording credentials ([6302129](https://github.com/yannelli/pi-rust/commit/63021293bf5b94164744a203fa8e97387e02a1eb))

## [0.13.38] - 2026-12-27

### Fixed

- **mcp:** cap oauth response bodies ([1bed9a4](https://github.com/yannelli/pi-rust/commit/1bed9a432c1b3127ce38cc3adf1195eaf6d60fdc))

## [0.13.37] - 2026-12-27

### Added

- **coding-agent:** simplify first-time setup (upstream f8149d1ab) ([3427140](https://github.com/yannelli/pi-rust/commit/3427140a7148383c7c2c0399e7bcb5647864709a))
- **coding-agent:** merge consecutive cache warming notices (upstream a013448fb) ([1ac149e](https://github.com/yannelli/pi-rust/commit/1ac149e4dd64c2c70ac1ae68e7fdf0d118f9b8ec))

### Fixed

- **tui:** detect Alacritty for OSC 8 hyperlinks (upstream 2af8a42f5) ([78eb5b9](https://github.com/yannelli/pi-rust/commit/78eb5b9c71eeffb7f8acbc1a1afeafe3117518c3))
- **chord:** do not count a pause of the process as link silence (upstream 9f7d909f8) ([952f6f7](https://github.com/yannelli/pi-rust/commit/952f6f79bc5f419479fec331cd35e9872fc6ee04))
- **telemetry:** escape control characters in rendered traces (upstream 378d45a05) ([c5f5a58](https://github.com/yannelli/pi-rust/commit/c5f5a58381118e5d8593e391ac25d103a02d2e06))
- **mcp:** answer 400 to a callback target that is no URL (upstream 22444492a) ([ddd4c67](https://github.com/yannelli/pi-rust/commit/ddd4c67757190e0ec86b2d092978a741f07182b1))
- **mcp:** read large stdio messages in linear time (upstream f6278a472) ([2f2d7df](https://github.com/yannelli/pi-rust/commit/2f2d7df406add7338b65dcc120fd45a421240b0e))
- **coding-agent:** reword /bug hint (upstream e3c632633) ([770dae3](https://github.com/yannelli/pi-rust/commit/770dae370e4a7d0bac4f2f12afa79d681b2ffb1f))
- **coding-agent:** name the interrupt key in the ! hint (upstream 745338811) ([5c33c17](https://github.com/yannelli/pi-rust/commit/5c33c17a1b2616f6cf95bfc8307dc0e24ba070f7))
- **coding-agent:** select best search match in /login (upstream 37b74c546) ([60a5f0b](https://github.com/yannelli/pi-rust/commit/60a5f0beadc032784f9c7183a8ed1dda43f1f739))
- **coding-agent:** keep /resume selection during reloads (upstream a635f3901) ([5ad14cb](https://github.com/yannelli/pi-rust/commit/5ad14cb3cf9165958c68d525afdb48098e211845))
- **coding-agent:** apply ctrl+o to pending bash output (upstream acd059b72) ([f39a1aa](https://github.com/yannelli/pi-rust/commit/f39a1aa8fd63af36b526a3b0662e4ec2da0591f5))
- **coding-agent:** confirm highlighted /llama search result (upstream bfafd8ed5) ([76bd389](https://github.com/yannelli/pi-rust/commit/76bd389e3736ecc05646200f82b74701ed53d787))
- **coding-agent:** keep selection when catalog refresh lands (upstream df0d88aac) ([e520433](https://github.com/yannelli/pi-rust/commit/e520433b79dfdddce49c777f52bc785ab6bbaf39))
- **coding-agent:** render session tree search cursor (upstream 2cfab7c26) ([775361a](https://github.com/yannelli/pi-rust/commit/775361ab09d98fcb604b51462432202e8e9c0cd9))
- **coding-agent:** preserve indentation in rendered diffs (upstream dca1f5552) ([d2d41d0](https://github.com/yannelli/pi-rust/commit/d2d41d0d48bc436bb5f2224bfff356e1158f91bc))
- **coding-agent:** keep ctrl+v as paste key on Windows (upstream 37b38e9f6) ([7239e47](https://github.com/yannelli/pi-rust/commit/7239e4757cf57c25081d2d67ac6817f91163a539))
- **coding-agent:** name unreachable llama.cpp server (upstream ea0f49a36) ([f12c5e8](https://github.com/yannelli/pi-rust/commit/f12c5e8519ac3a15d3fe38efb95822e743610865))
- **coding-agent:** report external editor failures (upstream 6454d07ec) ([1f1111e](https://github.com/yannelli/pi-rust/commit/1f1111ed5462fd9a3d213d14068e84844092df82))
- **coding-agent:** label skill diagnostics as warnings (upstream f14813e96) ([a8c18d7](https://github.com/yannelli/pi-rust/commit/a8c18d7f4f439860a3e4973c80c7947de805f929))
- **coding-agent:** show model scope in fullscreen header (upstream 7391dbb0f) ([1f59ce3](https://github.com/yannelli/pi-rust/commit/1f59ce3de9ccf3d7a84dde1d9371d3c407a1605f))
- **tools:** show an over-long line before a blank line in bash output (upstream 9e9609216) ([71e9da0](https://github.com/yannelli/pi-rust/commit/71e9da0ebaaf6f7ff22fc8bb22eec1352a551b52))
- **session:** skip turns without an answer in /copy (upstream ede360e4d) ([210b136](https://github.com/yannelli/pi-rust/commit/210b136895dde4b3663bc36f6d677d94028243dd))
- **export:** convert OSC 8 hyperlinks in HTML export tool output (upstream 0e1e3fc81) ([864b8ef](https://github.com/yannelli/pi-rust/commit/864b8ef690dbd19acb915ae18548879cf9750b7c))
- **mcp:** send provider tokens in pi mcp list (upstream 4d72d05bc) ([cd97f12](https://github.com/yannelli/pi-rust/commit/cd97f124f04cfa37c6ed1cc01cb0fd07fccddcca))
- **tools:** keep characters whole when truncating by UTF-16 units (upstream 9e870f6f0) ([7695111](https://github.com/yannelli/pi-rust/commit/7695111b62ff95c5349d25621fae761bac124fd7))
- **session:** summarize the selected prompt when navigating the tree (upstream 12a7ca7ee) ([85cdc92](https://github.com/yannelli/pi-rust/commit/85cdc92af555842cf8fd42482dd03a40b340749e))
- **session:** queue a prompt into a run another prompt started (upstream c0b022eb1) ([9d8d26c](https://github.com/yannelli/pi-rust/commit/9d8d26c6177e5eb6be55334b769813c70f4a8237))
- **session:** prevent prompt and tree navigation overlap (upstream 8a3e163b0) ([38b46c9](https://github.com/yannelli/pi-rust/commit/38b46c957dcf60f6cbc3ec3978f7ffb3104bde8e))
- **session:** clear delivered image-only queue entries (upstream a63c4ec5c) ([1bc0283](https://github.com/yannelli/pi-rust/commit/1bc028393c86f46e881d577374bffd40886cd5f8))
- **session:** reject a reload while running or compacting (upstream c3b938e3e) ([3acbb67](https://github.com/yannelli/pi-rust/commit/3acbb67001c309b1f70b88b5362757b9bf7a033a))
- **config:** load the user's keybindings in pi config (upstream b0c64f33c) ([7105c1a](https://github.com/yannelli/pi-rust/commit/7105c1a9c8ebf60d3cd4a64460b4775240dfdb7f))
- **tools:** accept Windows separators in find patterns (upstream 463b8f893) ([e7aef81](https://github.com/yannelli/pi-rust/commit/e7aef8189e16cb343a8c65452faa31f217b4273b))
- **tools:** match grep globs relative to path with a leading ./ (upstream 6bf2ab9bb) ([99d79b3](https://github.com/yannelli/pi-rust/commit/99d79b3452fc3a71a6e2a9d3e671bcba985eef0b))
- **tools:** correct find and ls limit edge cases (upstream 676af1d77) ([20b6830](https://github.com/yannelli/pi-rust/commit/20b6830131832faff600bcbe19bb928efec256d7))
- **startup:** dispose the runtime after the startup benchmark (upstream efb45b51d) ([555fe74](https://github.com/yannelli/pi-rust/commit/555fe74bae0ef5c8de4a70ef1d1e1a852771f256))
- **changelog:** ignore the prerelease suffix of the last seen version (upstream 9a1953961) ([5520171](https://github.com/yannelli/pi-rust/commit/5520171409174834afc84e6abcd2dfbd513d2a46))
- **compaction:** apply context edits to branch summary input (upstream d0fe21308) ([d31158f](https://github.com/yannelli/pi-rust/commit/d31158faa7b9172099f8f7f835cd3395d8e76d33))
- **coding-agent:** tighten the system prompt (upstream 705d047cb) ([b03aa18](https://github.com/yannelli/pi-rust/commit/b03aa18d3951ba26891e6d6248e165fd745d8288))
- **extensions:** pass host keybinding hints to renderers (upstream 9376c8d17) ([a610af0](https://github.com/yannelli/pi-rust/commit/a610af08d3a6c393f9a234f2e5139e27069b048d))
- **packages:** keep updating git packages when git clean fails (upstream e3da248ea) ([e301b77](https://github.com/yannelli/pi-rust/commit/e301b77cbf6b7243a50352de84bf02d19e1d6e78))
- **packages:** refresh temporary git sources pinned to a branch (upstream bec60c54b) ([26e67a4](https://github.com/yannelli/pi-rust/commit/26e67a44d59d64a61e836741c9cc9d2dbe4d5f57))
- **trust:** honor saved trust without trust-requiring resources (upstream 31ade0e0d) ([4c1eedc](https://github.com/yannelli/pi-rust/commit/4c1eedc1190a02597bb2d25b4350c89a630c18e9))
- **images:** pick the smaller of PNG and JPEG when resizing (upstream e7a0df27c) ([8e82248](https://github.com/yannelli/pi-rust/commit/8e822480465e1f813fb4079ff5a37f14a67c569b))
- **packages:** warn when an npm update leaves the version unchanged (upstream 0d23d5345) ([6a669dd](https://github.com/yannelli/pi-rust/commit/6a669ddd04071b1047bfc6feaabeb9a8a9c19cb1))
- **tui:** detect Orca terminals as Kitty-image capable (upstream f09d01b85) ([622b0d8](https://github.com/yannelli/pi-rust/commit/622b0d8ab28b1692b1906b7b137aefd02c6e1c7a))
- **tui:** treat ESC+Return with Shift held as Shift+Enter (upstream 86dc686cf) ([8bff45f](https://github.com/yannelli/pi-rust/commit/8bff45fa8594f49ccbe0f5a6225d5ca92bae073c))
- **tui:** stop writing OSC 133 prompt markers in regular mode (upstream 19ce8059c) ([567d1cf](https://github.com/yannelli/pi-rust/commit/567d1cf6ee2ce337e2f955d3b5a0d0b4ef69260e))
- **acp:** list only exposed pi tools in before_agent_start ([385b4f6](https://github.com/yannelli/pi-rust/commit/385b4f60157064f4d5fff852d0753d47c294bddb))

## [0.13.36] - 2026-12-27

### Fixed

- **mcp:** saturate oauth token expiry ([bbefd28](https://github.com/yannelli/pi-rust/commit/bbefd28123f19f706662be9f41ce13b28a9c3aec))
- **acp:** separate leading prompt blocks ([d956636](https://github.com/yannelli/pi-rust/commit/d9566368b2856fd6ae4993adb979d8917e3477f5))

## [0.13.35] - 2026-12-27

### Added

- **pi-js:** port readline terminal editing ([a301140](https://github.com/yannelli/pi-rust/commit/a3011405cc977dcb81b43c4503de1b9037111db0))

### Fixed

- **coding-agent:** support pi-open-tui components ([d106c61](https://github.com/yannelli/pi-rust/commit/d106c61030ef1e3693a238477e0f7000f4555e60))
- **interactive:** install startup keybindings before extensions ([7ee0eaa](https://github.com/yannelli/pi-rust/commit/7ee0eaaaf8180ab6dc65a0e2f8d50bc0d3cabcfa))
- **interactive:** accept edits during startup ([7c3ed3e](https://github.com/yannelli/pi-rust/commit/7c3ed3e7a49fddd940e63a6796aeaf4f60f79c4b))

## [0.13.34] - 2026-12-27

### Fixed

- **mcp:** refuse plain http for client registration ([6b30fc2](https://github.com/yannelli/pi-rust/commit/6b30fc23ab36e9537564ecaea845b468c8c8a5c4))

## [0.13.33] - 2026-12-27

### Added

- **extensions:** add pre-import extension loaders (#585) ([30fab9a](https://github.com/yannelli/pi-rust/commit/30fab9a69fdda389f4f1eedb1bcc9a15689fc940))

## [0.13.32] - 2026-12-27

### Added

- **pi-js:** support cli module input ([78cf264](https://github.com/yannelli/pi-rust/commit/78cf264f5bca57268c29c4cfc8d144bec4e80508))

### Fixed

- **durable:** Preserve due sleep timers ([fe344a7](https://github.com/yannelli/pi-rust/commit/fe344a796c7bcd1e6e12f6e9f746c700d349fa24))
- **pi-js:** preserve CLI input across preloads ([95a1b92](https://github.com/yannelli/pi-rust/commit/95a1b92c8a3d71d76adfb05f660d771d93d26169))

## [0.13.31] - 2026-12-27

### Fixed

- **acp:** Defer fresh agent sessions ([1ac6503](https://github.com/yannelli/pi-rust/commit/1ac650329e6eecddec759a8f32e010cfe6a89101))
- **acp:** Cache thinking levels per model ([f17213b](https://github.com/yannelli/pi-rust/commit/f17213b73e66cc9b8a76bcb224ec4bcb7ba41093))

## [0.13.30] - 2026-12-27

### Fixed

- **acp:** keep cancelled turn edits for undo ([a0daa6e](https://github.com/yannelli/pi-rust/commit/a0daa6ec46d65b769637d5207298bda6847218eb))

## [0.13.29] - 2026-12-26

### Fixed

- **mcp:** stop oauth credential requests following redirects ([cccc176](https://github.com/yannelli/pi-rust/commit/cccc176202959869c331dbcfb2cb050e90eb70bf))
- **acp:** link built-in Kiro to ACP docs ([cc76c44](https://github.com/yannelli/pi-rust/commit/cc76c446e6818e05278e2f670c464ccb0796d297))
- **acp:** select musl ACP registry targets ([40c2791](https://github.com/yannelli/pi-rust/commit/40c2791e0e70c89f6db429335e58805fc5fb71d6))

## [0.13.28] - 2026-12-26

### Fixed

- **acp:** restore Kiro v3 turns ([d8bd8a8](https://github.com/yannelli/pi-rust/commit/d8bd8a8820b5dade07f1b93c982319c79f619e31))
- **acp:** bound workspace scans ([9108ca8](https://github.com/yannelli/pi-rust/commit/9108ca89abb10c90dda9d071c77c4800cbad4db9))

## [0.13.27] - 2026-12-26

### Added

- **extensions:** suggest verified native ports ([5cf8b6e](https://github.com/yannelli/pi-rust/commit/5cf8b6e0fcf2f34f8063d4341d9d023dc1e13219))
- **coding-agent:** add experimental settings command ([236e5b8](https://github.com/yannelli/pi-rust/commit/236e5b80be421c4e23e40fc96bf1a34f7ec8243f))
- **pi-js:** run asynchronous module hooks ([a994b37](https://github.com/yannelli/pi-rust/commit/a994b37e37481f8f1b3085bad0dc8d4ab295f7ed))

### Changed

- **extensions:** enable QuickJS startup cache ([64300ad](https://github.com/yannelli/pi-rust/commit/64300ade43072994c24e6adc4c6cbba168190e4e))
- **pi-js:** cache transpiled extension files ([2ef5b3d](https://github.com/yannelli/pi-rust/commit/2ef5b3d734e12eb45047bd7259de33cb195d43c2))

### Fixed

- **coding-agent:** hide empty experimental suggestions ([277ac62](https://github.com/yannelli/pi-rust/commit/277ac6257885dc8444e00b71a7e1fa19ce4ac03f))
- **tui:** end the autocomplete request on a stale answer ([378740b](https://github.com/yannelli/pi-rust/commit/378740badfb05eb251b62a55d04d891e190a19fb))
- **extensions:** support ZenTUI rendering hooks ([896ad6f](https://github.com/yannelli/pi-rust/commit/896ad6ffbabd29545eb418d3b9b66e578fc93c76))
- **extensions:** fix pi-arnative loading ([535fd92](https://github.com/yannelli/pi-rust/commit/535fd92d4b6a634b5365b3947286017690a11549))
- **acp:** restore cleared steering drafts ([307e72d](https://github.com/yannelli/pi-rust/commit/307e72d253a33b16848448a01cc8de1aae5644ad))
- **cli:** answer --version and --help beside an extension flag ([0ef3b4b](https://github.com/yannelli/pi-rust/commit/0ef3b4bb0ec6a363ea9c4988de4751eca04964fb))
- **acp:** recover missing pi sessions ([7fdd04e](https://github.com/yannelli/pi-rust/commit/7fdd04ec37b08b68d6f1cfd85c506130ececec79))
- **pi-js:** preserve loader runtime state ([9b49493](https://github.com/yannelli/pi-rust/commit/9b49493cd6f116a201d84dfeb0c31b5f75b38b83))
- **pi-js:** preserve missing package targets ([3d44234](https://github.com/yannelli/pi-rust/commit/3d44234577887c26340a49a96657aaeb49889b23))
- **pi-js:** resolve inline module dependencies ([fe7e130](https://github.com/yannelli/pi-rust/commit/fe7e1305b44c64ac15b067f123227391a7d2d797))

## [0.13.26] - 2026-12-26

### Fixed

- **acp:** preserve local session history ([01386f3](https://github.com/yannelli/pi-rust/commit/01386f3baca8f58d705aa71a317666347af41225))
- **acp:** preserve agent session inputs ([631781f](https://github.com/yannelli/pi-rust/commit/631781fd612ea4258111ffbd71fa940a75b4992a))
- **models:** avoid duplicate startup checks ([a03034b](https://github.com/yannelli/pi-rust/commit/a03034ba6c5b8ff8c0ce7c0e5fa49b004aae11bd))

## [0.13.25] - 2026-12-26

### Fixed

- **pi-js:** release closed tcp listeners ([331f4ab](https://github.com/yannelli/pi-rust/commit/331f4abff93720e9b3a98c5cfc0a49f21aa69dbe))

## [0.13.24] - 2026-12-26

### Added

- **pi-js:** match process and DNS events ([ead5877](https://github.com/yannelli/pi-rust/commit/ead58772f66693aa9c6e234af1d581a2a96cd3db))
- **pi-js:** support Intl list locales ([d7fbadc](https://github.com/yannelli/pi-rust/commit/d7fbadc5173f8ce0811cafca0a77f525d5567017))

### Fixed

- **pi-js:** check platform DNS results ([c9bacd6](https://github.com/yannelli/pi-rust/commit/c9bacd6843b3a4b0dda46817cab54dccb2596b1e))
- **pi-js:** match dynamic import timing ([e7eb3b4](https://github.com/yannelli/pi-rust/commit/e7eb3b4a5c9f79dce4d8ec21a4db78eb703f5afa))

## [0.13.23] - 2026-12-26

### Fixed

- **compaction:** split oversized summary requests ([b98c678](https://github.com/yannelli/pi-rust/commit/b98c67879b1bf68d666823eb6f398523371eaac7))

## [0.13.22] - 2026-12-26

### Added

- **pi-js:** support Node worker messaging ([ba1487f](https://github.com/yannelli/pi-rust/commit/ba1487f550ca70f772bd19844e0654348f1e6a98))
- **quickjs:** support shared worker memory ([c22eaca](https://github.com/yannelli/pi-rust/commit/c22eaca16d1b4fb46fa26d441dcb358cc76baafc))
- **quickjs:** read bytecode against a shared source ([f8cfe53](https://github.com/yannelli/pi-rust/commit/f8cfe5338e9711bf01827deb8344ce2cc89c1c62))

### Changed

- **pi-js:** precompile the worker bootstrap ([7dfc274](https://github.com/yannelli/pi-rust/commit/7dfc27444bc662a3a8a08f75bc2ddbe60eeda86d))
- **pi-js:** load built-in modules from bytecode ([db2b8e5](https://github.com/yannelli/pi-rust/commit/db2b8e55ddab3ab436b37b75f15aedf6b2bafaa1))

### Fixed

- **coding-agent:** keep slow completions usable ([058f2cd](https://github.com/yannelli/pi-rust/commit/058f2cd3f23626a39a98911de3ce3395e4646849))
- **tui:** list arguments typed while loading ([68ac8be](https://github.com/yannelli/pi-rust/commit/68ac8bedc3347efb990d24161335ad56d9a4fb7e))
- **coding-agent:** keep completions in extension editors ([daf6527](https://github.com/yannelli/pi-rust/commit/daf6527f930b27b4af8c8a71bc50590a02ba6dbe))
- **tui:** list command arguments on Tab ([94a11fd](https://github.com/yannelli/pi-rust/commit/94a11fd69f059b4e5f29532fa2ee588ce590e150))
- **tui:** keep open completion lists ([3f1bdbf](https://github.com/yannelli/pi-rust/commit/3f1bdbfac87dcdcc8e01d72226eeef87462e8cd4))
- **pi-js:** collect worker backing stores ([8501d41](https://github.com/yannelli/pi-rust/commit/8501d4153daa6d67ebe5d63131d1d4c8045bab54))
- **quickjs:** bound repeated diagnostic text ([8807e4d](https://github.com/yannelli/pi-rust/commit/8807e4d341f35dfaab00df30ad93fc0160501def))
- **pi-js:** stop terminated worker callbacks ([04e7c3e](https://github.com/yannelli/pi-rust/commit/04e7c3e63e43c2dd8738a2296178dda4f0e1df0f))
- **pi-js:** preserve stream async context ([f972f1d](https://github.com/yannelli/pi-rust/commit/f972f1daa22e2b3e80efe6e9210669f177296694))
- **quickjs:** match Node error values ([a4ebe7c](https://github.com/yannelli/pi-rust/commit/a4ebe7c84c706d408c90f1064c3d9ad43e320d85))
- **quickjs:** bound shared source traces ([ffff3d1](https://github.com/yannelli/pi-rust/commit/ffff3d1e9c1f3a3c31e6da4b21c76a8c0900f280))

## [0.13.21] - 2026-12-26

### Added

- **coding-agent:** integrate ACP session controls ([c4025cb](https://github.com/yannelli/pi-rust/commit/c4025cbafc5a1c987c8c8e144d8516fc1eb6980e))
- **ai:** negotiate ACP session capabilities ([2b04259](https://github.com/yannelli/pi-rust/commit/2b04259a7f079ead270e6b196a94bd9d8762b621))

## [0.13.20] - 2026-12-25

### Added

- **coding-agent:** show extension package changelogs (upstream b4b72a351) ([cc38efd](https://github.com/yannelli/pi-rust/commit/cc38efd87697f171a37128b1b9b94c055e4986bf))
- **coding-agent:** add custom self-update command (upstream 8bc94b19f) ([d0a3918](https://github.com/yannelli/pi-rust/commit/d0a3918e80914b5cdc85092bb5da742d0ad8cf7b))
- **coding-agent:** add pi.appendUsage() for extensions (upstream 49e0b0065) ([514c648](https://github.com/yannelli/pi-rust/commit/514c6482324fb67c79a811ec25763097348ba284))
- **coding-agent:** name the model in the system prompt (upstream 9a71cb569) ([c2a3a61](https://github.com/yannelli/pi-rust/commit/c2a3a6178173fe891e8d6ee0598c3708ca3d6b68))
- **coding-agent:** move provider defaults to newer models (upstream d84123b32) ([2617511](https://github.com/yannelli/pi-rust/commit/26175111ca163dc08ff4d25bba60280464a6d490))
- **coding-agent:** default Anthropic model to Opus 5.5 (upstream b425754a2) ([7396ec6](https://github.com/yannelli/pi-rust/commit/7396ec622de2987026d10a9b245b50eb75aad4f4))
- **ai:** add requiresNonNullAssistantContent compat flag (upstream 14b804d80) ([da8a283](https://github.com/yannelli/pi-rust/commit/da8a283c83fb35b9047c64187f81b37d3488572a))
- **coding-agent:** add one setting per notice ([5018ea2](https://github.com/yannelli/pi-rust/commit/5018ea2abde563fbcd791ae42139861fd9cafb0a))
- **coding-agent:** default cacheWarming to idle (upstream 7bcc15c92) ([df03382](https://github.com/yannelli/pi-rust/commit/df033824c65a722a98f628365c78a980f0eef7f2))
- **durable:** telemetry-sqlite schema v2 with microsecond span times (upstream d84a9b8f1) ([e8a65f2](https://github.com/yannelli/pi-rust/commit/e8a65f27ac88b67f03ebbfa12b8de3e0ee8fcea6))
- **durable:** give programs 1 MiB of bash output (upstream 8e9c39d9d) ([cba4ef9](https://github.com/yannelli/pi-rust/commit/cba4ef9470660356bae2b86706aa8f15457aa754))

### Changed

- **chord:** diff a window shifted by k items by identity (upstream 8bbc119b9, upstream ca4badd82) ([8d3dabd](https://github.com/yannelli/pi-rust/commit/8d3dabd119f90d6143e1690bbc68d9864799dd97))

### Fixed

- **coding-agent:** decode file URLs to Windows paths ([feefd8d](https://github.com/yannelli/pi-rust/commit/feefd8deaec9cdda433c54eed0049f0693c807e7))
- **coding-agent:** print resume command on own line (upstream 63dec2621) ([1fb6213](https://github.com/yannelli/pi-rust/commit/1fb6213f233214a5911c33edc316f56828b54d4f))
- **coding-agent:** name the file in read image notes (upstream d1c51309e) ([0002497](https://github.com/yannelli/pi-rust/commit/0002497dbb1814926c1191d13194215b57694dd2))
- **coding-agent:** keep read's non-vision image warning out of what the model gets (upstream 4be4cb4f5) ([ac3520a](https://github.com/yannelli/pi-rust/commit/ac3520a62ca78d47d1f19c93af092f7a5d048dfe))
- **coding-agent:** derive the form count from forms itself (upstream ef38d6842) ([8eae892](https://github.com/yannelli/pi-rust/commit/8eae892f29dc66025064d8fdaee3f39206196a35))
- **coding-agent:** file URL forms round-trip; find_file stops on abort (upstream 53128d97f) ([39e3dfa](https://github.com/yannelli/pi-rust/commit/39e3dfa18ae9ac6a48b33d925dcb34da443e97d7))
- **coding-agent:** one lookup rule for every file tool (upstream b6ec42098) ([29ee3d3](https://github.com/yannelli/pi-rust/commit/29ee3d3b5d54a23f0ae2142ec63efa4486ec2eee))
- **coding-agent:** tool path lookup by existence, in queue order, abortable (upstream 0eff2eb14) ([3752f3c](https://github.com/yannelli/pi-rust/commit/3752f3c835c7e4eb4521c611a0b71e69e7c16f59))
- **coding-agent:** tool paths keep Unicode spaces; reads try the path as written first (upstream 74be1a014) ([aca6063](https://github.com/yannelli/pi-rust/commit/aca606310476dbe6ee79843e8ea61d273c486fc8))
- **coding-agent:** cycle to the only model in scope when the active model is outside it (upstream 5732bac06) ([4eb4f5b](https://github.com/yannelli/pi-rust/commit/4eb4f5b4c6d8b01613a2c7cba964f2d1d9a271fb))
- **coding-agent:** keep apostrophes in prompt template arguments (upstream 96667f342) ([fef1f08](https://github.com/yannelli/pi-rust/commit/fef1f08acf0b0a66ac19bc421e81ae97879881db))
- **coding-agent:** do not count !! output in the context token estimate (upstream e73029b8e) ([82c259c](https://github.com/yannelli/pi-rust/commit/82c259cbc24671b756fcaa8d0a7077d4994019eb))
- **coding-agent:** report native exit codes in the powershell tool on Windows PowerShell 5.1 (upstream c9dd2c530) ([65e2478](https://github.com/yannelli/pi-rust/commit/65e2478cd584b39506838f1140002b40744b7d37))
- **ai:** share the auth.json lock across symlinked paths (upstream 081a6e87f) ([79e8ee3](https://github.com/yannelli/pi-rust/commit/79e8ee3f38d8413199b124862e98c80512776cf6))
- **coding-agent:** anchor find path patterns at the search path (upstream 282b01c80) ([842d30f](https://github.com/yannelli/pi-rust/commit/842d30f4535a529fff30c9cb30fea2b1c6a9e3fa))
- **coding-agent:** resize images in queued steering and follow-up messages (upstream 4cf69332c) ([2dd8ea2](https://github.com/yannelli/pi-rust/commit/2dd8ea24b208835561f8422ab6c4899b05af094a))
- **coding-agent:** report the shell exit code when bash times out after the shell exited (upstream 06aa6563e) ([b5a805e](https://github.com/yannelli/pi-rust/commit/b5a805e9ce1a4434b82a0768e8989828ab34c292))
- **coding-agent:** keep bash output when the tail is one over-long line (upstream 935f0ac0c) ([9df3331](https://github.com/yannelli/pi-rust/commit/9df3331295a5dde3417f2fb5bf3b324878642588))
- **coding-agent:** count all usage in the exported session header (upstream ef2c4592f) ([c464e87](https://github.com/yannelli/pi-rust/commit/c464e879dc48c5c32db37e893e9454f3fec834f9))
- **coding-agent:** insert $ literally in exported HTML (upstream 41da1a524) ([999dda8](https://github.com/yannelli/pi-rust/commit/999dda89a743c7908e63b3087cb7bb94ede1f614))
- **coding-agent:** keep each line's ending in edits and diff only around the changes (upstream d448c51e2) ([eae93dc](https://github.com/yannelli/pi-rust/commit/eae93dc63192b5a0d77f75730a6c6fb86efa637f))
- **ai:** omit empty tools array (upstream 7a6bd5a97) ([e4643a5](https://github.com/yannelli/pi-rust/commit/e4643a54e2f6d27093f2570725df4c4ecce21e76))
- **ai:** replay Copilot reasoning_opaque (upstream ede8bdca0) ([981f7c7](https://github.com/yannelli/pi-rust/commit/981f7c7ea735fc74c20ca48b70e95ac2b4e87fc2))
- **ai:** preserve reasoning_details signatures (upstream a9ee7a358) ([793ff97](https://github.com/yannelli/pi-rust/commit/793ff972c630d8d28917946cd0c8a75ea2799f01))
- **ai:** skip earlier reasoning for Bedrock Kimi K3 (upstream f81d4bfda) ([0fa32ba](https://github.com/yannelli/pi-rust/commit/0fa32ba50c045ddbc9cbb2566da6f0a5c3b07b74))
- **ai:** support xhigh thinking on Gemini (upstream 001ffff32) ([8d0623b](https://github.com/yannelli/pi-rust/commit/8d0623becb9e9342377a1c03cb7f7cdc338c8be6))
- **ai:** detect prefixed Gemini 3+ IDs (upstream fe8a6f5dc) ([0f5a34d](https://github.com/yannelli/pi-rust/commit/0f5a34df3ff9ddacd5832d76ef404342a0da2509))
- **ai:** send Mistral tools non-strict (upstream 2c2a77f9f) ([2219f41](https://github.com/yannelli/pi-rust/commit/2219f41a0e6e792ac610bf750c821f1b7c984bf9))
- **ai:** fall back from untyped strict schemas (upstream 406e719a6) ([84161cb](https://github.com/yannelli/pi-rust/commit/84161cb81fa91244534ed957720a1c2da8da6aba))
- **ai:** replay Responses tool calls completed (upstream 69a699348) ([ecb0785](https://github.com/yannelli/pi-rust/commit/ecb07855c595e55016d44d81ea6e0896b9958867))
- **ai:** leave room for OpenRouter input overcount (upstream 0a4fad548) ([499cb28](https://github.com/yannelli/pi-rust/commit/499cb286ee1b1cc2e2afd92087a709bbbb2e6494))
- **ai:** default instruction role to system (upstream b82477b7b) ([676a61c](https://github.com/yannelli/pi-rust/commit/676a61c976011325c0e9e823e14de1c1eb98069d))
- **tui:** only style Markdown links a terminal can open (upstream 119d5c9e1) ([cba2feb](https://github.com/yannelli/pi-rust/commit/cba2feba2c615ab3dbcee072276df20b9d61b1cd))
- **tui:** drop styled space at wrap boundary (upstream 2ce9d527d) ([50b9546](https://github.com/yannelli/pi-rust/commit/50b95463ef025af591730c7debe23c5f70ddcbb4))
- **tui:** keep Markdown after unclosed currency dollar (upstream 362bf6f1b) ([c723683](https://github.com/yannelli/pi-rust/commit/c7236835a1598d1bce06926b11961df086702a2c))
- **tui:** hide HTML comments in Markdown (upstream 54280c4ff) ([720bff2](https://github.com/yannelli/pi-rust/commit/720bff287ac1655dba1756b62d13213ab725b8c0))
- **tui:** keep scroll position on width change (upstream 07404b38e) ([e88b4f0](https://github.com/yannelli/pi-rust/commit/e88b4f0a203abe6b324907d54262f2432f2698df))
- **tui:** stop cursor markers leaking to terminal (upstream 25490ea49) ([6ed5256](https://github.com/yannelli/pi-rust/commit/6ed52568e5c663c17c79f8e6213fd1ed5a972b52))
- **tui:** keep Kitty image IDs within i32 (upstream ed0f27d62) ([1d35503](https://github.com/yannelli/pi-rust/commit/1d355031d6cf0a7d4fb61ff3e5972e8b7b8825ea))
- **tui:** move repeated prompts to front of history (upstream 06a20368a) ([cdca81d](https://github.com/yannelli/pi-rust/commit/cdca81da12d1f533159f15a960662b8372fab4c9))
- **tui:** put Input cursor after set value (upstream 35b9817da, upstream 1baa42441) ([8d24955](https://github.com/yannelli/pi-rust/commit/8d24955a8e5022ec32d643a3bfa1216d8027c61e))
- **tui:** Enter on path menu does not submit (upstream 9a7cfba47) ([3ce03e1](https://github.com/yannelli/pi-rust/commit/3ce03e1b625a2cf82e08944c7472080659dcf3db))
- **tui:** rank model word with version in fuzzy search (upstream b60ee7a4c) ([878805a](https://github.com/yannelli/pi-rust/commit/878805afeb5c9ac5be85e1a783c447ab64d63f61))
- **durable:** bind scan and trace page limits as LIMIT +? (upstream 28e57fcbe) ([bf3f0b0](https://github.com/yannelli/pi-rust/commit/bf3f0b0ceb05ef85917d04525720a27a14cffd23))
- **chord:** treat a regular file at a socket-file lock path as stale (upstream 7aed50ae8) ([24d639e](https://github.com/yannelli/pi-rust/commit/24d639eaca117370bcec9f5d05e144b20b0fcef9))
- **chord:** admit a routed host even when the relay that spawned it is gone (upstream c09c98d7d) ([c9d6d26](https://github.com/yannelli/pi-rust/commit/c9d6d26f8601965a22062e7458ffe083630f8ab0))
- **env:** keep reading output after exit (upstream b48c675a9) ([6715f0d](https://github.com/yannelli/pi-rust/commit/6715f0dcacd8531ee45a34cfeb21fd73e8382886))
- **env:** reply spawn_error when helper threads fail (upstream 92c1da1f6) ([e981d0f](https://github.com/yannelli/pi-rust/commit/e981d0f81ce22b826508342fe0932c04b1fedad5))
- **env:** kill daemon commands on SIGTERM, SIGINT, SIGHUP (upstream b6d5c2ecd) ([799bd88](https://github.com/yannelli/pi-rust/commit/799bd880a1a7f7b6313e62ca57cdac02653f67af))
- **env:** kill a terminal's whole session on close (upstream 3da8737d6) ([3e37ba9](https://github.com/yannelli/pi-rust/commit/3e37ba90bcaff02e15c7e6ab332c260fb0fcd419))
- **env:** send oversized watch change lists as overflow (upstream 102d12871) ([3d69d24](https://github.com/yannelli/pi-rust/commit/3d69d24f51644d12725d5d03e4fd650ac21dc741))
- **env:** start the silence check after hello (upstream 1dadc97f3) ([df185bc](https://github.com/yannelli/pi-rust/commit/df185bc834cb9e84209061dba060c57fe20a8e02))
- **durable:** keep Unicode spaces in tool paths (upstream d5d8eb722) ([77a455a](https://github.com/yannelli/pi-rust/commit/77a455a73713775ef8d06229e95418eca27ec3db))

## [0.13.19] - 2026-12-25

### Added

- **extensions:** shortcuts for an empty editor ([a217983](https://github.com/yannelli/pi-rust/commit/a2179838a54a8fbd24bcac61af9a2fc64b13dc0a))
- **extensions:** hand the terminal to another program ([700c193](https://github.com/yannelli/pi-rust/commit/700c193c1a4f48940751b229bde74e71efdfeb6a))
- **packages:** shell commands from extensions ([3a31a58](https://github.com/yannelli/pi-rust/commit/3a31a583bb4ac84f5df77001040ad6c8be5c736c))
- **mcp:** OAuth sign-in in two halves (upstream bb266bf35) ([2b3cbee](https://github.com/yannelli/pi-rust/commit/2b3cbee4edb720e51ceec17e5d6c23b2846e1aed))

### Fixed

- **durable:** keep non-vision image note out of results ([b601e69](https://github.com/yannelli/pi-rust/commit/b601e697e3f34c8df925fc16fefe9060883976b5))
- **mcp:** refresh redirect URI, cancellable lock wait (upstream 797e122cb) ([7811ef6](https://github.com/yannelli/pi-rust/commit/7811ef63e2d96143c52941811829980b65912df1))

## [0.13.18] - 2026-12-25

### Added

- **extensions:** add authProvider footer stat ([8c8c05f](https://github.com/yannelli/pi-rust/commit/8c8c05f2718bbb44e29915747b7e4e42a75e2194))
- **extensions:** add missing pi-ai and pi-tui exports ([fae31ee](https://github.com/yannelli/pi-rust/commit/fae31eefc9622b27ebcb25a713b791aca8391b43))
- **extensions:** add ui.custom abort signal ([4f8d41e](https://github.com/yannelli/pi-rust/commit/4f8d41e5182534cd3f2992ec4202402abb090b7e))

### Fixed

- **durable:** drop compaction summary maxTokens cap (upstream 773096070) ([ffced9f](https://github.com/yannelli/pi-rust/commit/ffced9f9f47765f3fa995e51955bff2a73e828dd))
- **mcp:** accept CR-only SSE line endings (upstream b64e6badd) ([77cb88f](https://github.com/yannelli/pi-rust/commit/77cb88f26b59a15c8313ae8fa080a4320d462c8b))
- **mcp:** match responses echoing string ids (upstream c717e647d) ([7db1653](https://github.com/yannelli/pi-rust/commit/7db1653b60f37bfda73efebe6bbf615a2fddfd43))
- **xtask:** compare nested settings and skip vitest config ([7fa8b3a](https://github.com/yannelli/pi-rust/commit/7fa8b3ace4d873c036ee06cd34ef38cfe05740eb))
- **extensions:** skip registry flush on reads ([19921cf](https://github.com/yannelli/pi-rust/commit/19921cfe995e80337ff3ca329ee8f36d674222b5))
- **usage:** end the usage hold on a new login ([e40d203](https://github.com/yannelli/pi-rust/commit/e40d2033f20d7c12cc558ef214a6f56d4f8cad68))
- **usage:** share concurrent usage refreshes ([dca9c20](https://github.com/yannelli/pi-rust/commit/dca9c20a035e803224cda3b09251911df2559d6e))
- **usage:** hold rate-limited usage until retry-after ([9e1206b](https://github.com/yannelli/pi-rust/commit/9e1206bebc3c5fe7df928eff7aef11212d3385ee))

## [0.13.17] - 2026-12-25

### Fixed

- **quickjs:** terminate error messages over 2 GiB ([2a522d2](https://github.com/yannelli/pi-rust/commit/2a522d2d3b7453c8f73e67729edf6df34a379dd3))

## [0.13.16] - 2026-12-25

### Changed

- **quickjs:** count yield* placeholders per statement depth ([92acc5c](https://github.com/yannelli/pi-rust/commit/92acc5c4ebda5b56907d2fb8373f4e5c157d2932))

## [0.13.15] - 2026-12-24

### Added

- **quickjs:** name iteration errors like V8 ([bf7ba21](https://github.com/yannelli/pi-rust/commit/bf7ba218cd241ffe45180c9299974c5d7568444a))

### Changed

- **quickjs:** keep each class's last arena ([e4a6e40](https://github.com/yannelli/pi-rust/commit/e4a6e40dbf1e9963885d601a9e6fa68516847d85))
- **quickjs:** allocate call-site state lazily ([bdbb05f](https://github.com/yannelli/pi-rust/commit/bdbb05fca6e855feafa0cfd387706985f009ca7d))

### Fixed

- **acp:** keep pi's auto-approve label unique ([6a2e81c](https://github.com/yannelli/pi-rust/commit/6a2e81c462c5c66f95977452a9aac8fa89349856))

## [0.13.14] - 2026-12-24

### Added

- **pi-js:** print callees like V8's CallPrinter ([f24425f](https://github.com/yannelli/pi-rust/commit/f24425f8a5d2cd1106c186a508bde0d8c1000703))
- **acp:** Add session auto-approval ([0d07b9d](https://github.com/yannelli/pi-rust/commit/0d07b9d15a2b5e3f3ca44969a99edbb88112d264))

### Changed

- **pi-js:** format error messages without vsnprintf ([8ac1991](https://github.com/yannelli/pi-rust/commit/8ac199101c66e728205717fe5f25d60f15a5f637))

### Fixed

- **quickjs:** bound call-site names ([0e940d2](https://github.com/yannelli/pi-rust/commit/0e940d25f50db713c7c0587384369501ce14b8ba))
- **pi-js:** name array pattern values like V8 ([abaf8e8](https://github.com/yannelli/pi-rust/commit/abaf8e81dde5f083ba922a1e8e976b05d69acda1))
- **quickjs:** accept let of and delete through a comma ([3ee8069](https://github.com/yannelli/pi-rust/commit/3ee8069110b49d3360720d7ef4b9e323c14db806))

## [0.13.13] - 2026-12-24

### Added

- **quickjs:** word parser and RegExp errors like V8 ([d5f3775](https://github.com/yannelli/pi-rust/commit/d5f377533ba6f80db35d134095c0a3cb493b17c8))
- **http:** parse with llhttp ([f69ce5c](https://github.com/yannelli/pi-rust/commit/f69ce5cfdc1d3411b99a8676dd84c41c41ec43e5))

### Changed

- **quickjs:** index global variables by name ([65c1bc5](https://github.com/yannelli/pi-rust/commit/65c1bc5ad7e2328a09dc91e38912a5129a537ce9))
- **quickjs:** restore parse and throw speed ([654f544](https://github.com/yannelli/pi-rust/commit/654f544e0f1f176a26cbea85b170c2eb1afc041b))

## [0.13.12] - 2026-12-24

### Fixed

- **coding-agent:** satisfy Clippy 1.101 in the footer ([aca0b7a](https://github.com/yannelli/pi-rust/commit/aca0b7a26d5a9eff7bc97ff629fd073e2f8d55fa))

## [0.13.11] - 2026-12-24

### Fixed

- **quickjs:** word nullish iterator reads like V8 ([6b91745](https://github.com/yannelli/pi-rust/commit/6b91745c341c7c0e7a0b958e0645a1cae53c19df))
- **quickjs:** name Reflect methods in errors ([81774e2](https://github.com/yannelli/pi-rust/commit/81774e21a54b5a6b232ded9aea5a7d2f93fc2b9b))
- **codemode:** match V8 TDZ message ([77fe5d9](https://github.com/yannelli/pi-rust/commit/77fe5d9bb2b1456fcefe863a1f82cd2147f34c6e))
- **quickjs:** name callees in V8 errors ([c922925](https://github.com/yannelli/pi-rust/commit/c9229257faf6889d4850b09e7eccfc7f10dfc7a6))
- **quickjs:** match V8 builtin errors ([fd406da](https://github.com/yannelli/pi-rust/commit/fd406da67ba55f3e2fad8cdd05d2bb6459f692eb))
- **quickjs:** match V8 property and class errors ([ab55cea](https://github.com/yannelli/pi-rust/commit/ab55cea78ae3dae558a7d4290dfaee1863cebbec))

## [0.13.10] - 2026-12-24

### Added

- **pi-js:** scan CommonJS export names ([55d1d68](https://github.com/yannelli/pi-rust/commit/55d1d682b52a26d794c88e584d4271a184266644))

### Fixed

- skip unmatched tool results ([4e4ee5b](https://github.com/yannelli/pi-rust/commit/4e4ee5bcc4318b2d89abc999c62f2131505b20f9))
- **pi-js:** match Node require cycle errors ([fb8033f](https://github.com/yannelli/pi-rust/commit/fb8033f942e4a9e088a5c36f4ff2a548cb9cd071))
- **pi-js:** fail only importers of missing names ([1482d70](https://github.com/yannelli/pi-rust/commit/1482d70fe127f888113a399d633cac0b939539d5))
- **pi-js:** run imported CommonJS files in order ([091b756](https://github.com/yannelli/pi-rust/commit/091b756fa9ef72621431d3f505f3caa926a25726))

## [0.13.9] - 2026-12-24

### Added

- **coding-agent:** expose live footer data ([6540ba1](https://github.com/yannelli/pi-rust/commit/6540ba1629a7ac8ffaff21a7931bbe476c8181e6))
- **cli:** Support upstream version reporting ([c487be9](https://github.com/yannelli/pi-rust/commit/c487be949299add3c0750f7c3ef8cbcc259ac8eb))

## [0.13.8] - 2026-12-23

### Added

- **coding-agent:** show active fast mode and advertise model support ([cc6c7ec](https://github.com/yannelli/pi-rust/commit/cc6c7ec91bac9dc9d60f317207b1dfded9c21910))

### Fixed

- **update:** retry Windows sharing violations when moving pi.exe aside ([de8d84f](https://github.com/yannelli/pi-rust/commit/de8d84ff063dc83dfe7e235dc6e6481b8bb40126))
- **compaction:** retain original user messages ([03e325c](https://github.com/yannelli/pi-rust/commit/03e325c8d51d19f76ab7558ac2e984e132eb543b))
- **rpc:** list the thinking levels available for each model ([92169ab](https://github.com/yannelli/pi-rust/commit/92169ab8f5a4c467b9373bbb669fa59bedc2937e))

## [0.13.7] - 2026-12-23

### Fixed

- **ai:** omit temperature for Claude Sonnet 5 (upstream 4b9777737) (#453) ([29776f9](https://github.com/yannelli/pi-rust/commit/29776f91ec1c1649f929dc7a6fa476c4d9323031))

## [0.13.6] - 2026-12-23

### Added

- **coding-agent:** add --agent-dir and carry it in the resume command (upstream dd71a6fc7) ([7d18e5e](https://github.com/yannelli/pi-rust/commit/7d18e5e610bdb5bd2139295d988d5c8c6fd9baea))

### Fixed

- **deps:** upgrade wasmi, zip, p521, url, serde_json and curve25519-dalek for security advisories ([aa645f9](https://github.com/yannelli/pi-rust/commit/aa645f97d5cd9c059d81bcba47a903cf0640cdf8))

## [0.13.5] - 2026-12-22

### Fixed

- **mcp:** stop what a stdio MCP server started when it exits first ([f500ff1](https://github.com/yannelli/pi-rust/commit/f500ff1524f85c22abb1b95fc2a5281bba26aac2))

## [0.13.4] - 2026-12-22

### Fixed

- **durable:** clean up provider resources when a harness closes (upstream 64c96d00d) ([573b4e9](https://github.com/yannelli/pi-rust/commit/573b4e91d2f3c7d753b99f2727e7d12b54f8bbf5))
- **ai:** close cached Codex WebSockets when a session ends ([8b545f1](https://github.com/yannelli/pi-rust/commit/8b545f16e475c1bca8d27de8e7ea64c2d93b2741))

## [0.13.3] - 2026-12-22

### Fixed

- **ai:** keep the declared schema dialect in non-strict Anthropic tools (upstream 4245b07b4) ([64d843c](https://github.com/yannelli/pi-rust/commit/64d843c006381e67abffb4416ae5dc82b17977a9))
- **ai:** keep root additionalProperties in non-strict Anthropic tools (upstream aa47cedce) ([29d352a](https://github.com/yannelli/pi-rust/commit/29d352aae3583f364fa3d1a3973f5bebaf41d5d6))

## [0.13.2] - 2026-12-22

### Added

- **durable:** pending namespaces whose tools arrive late (upstream d3a56cf94) ([4fe5e3b](https://github.com/yannelli/pi-rust/commit/4fe5e3badf6f9c64ab172d519fd0bec1fea91d1d))
- **coding-agent:** pending namespaces for MCP servers that are still connecting ([9eddfcd](https://github.com/yannelli/pi-rust/commit/9eddfcd5ee00ddec1891ac52544ae238ab5e10a5))
- **ai:** add Claude Opus 5.6 and Sonnet 5.6 (upstream d115dd497) ([9cf6fb0](https://github.com/yannelli/pi-rust/commit/9cf6fb0bb9af24f894158e6a4bdf6862f2e38fab))

### Fixed

- **ai:** remember Claude strict tool rejections per session and handle schema_enforcement_failed (upstream 45344bd3a, upstream 0f4cef67b) ([875f5ae](https://github.com/yannelli/pi-rust/commit/875f5aea6923afceadec7ffab10e83b470ecbea4))

## [0.13.1] - 2026-12-22

### Fixed

- **durable:** tell the model to call script-only tools from codemode (upstream c97567e53) ([0981765](https://github.com/yannelli/pi-rust/commit/0981765f2b2e6fb89ae5dea1f17e0d2e77c0f9e8))

## [0.13.0] - 2026-12-22

### Breaking Changes

- **codemode:** look up APIs with api() and list tools in a codemode prompt section ([a0b30f7](https://github.com/yannelli/pi-rust/commit/a0b30f7312ab359fd6798e6ad398628ae0f49815))

### Added

- **coding-agent:** extension tools answer direct calls with directCallError ([c845d63](https://github.com/yannelli/pi-rust/commit/c845d637922e275e4bc842c5db582c06df65567e))

### Fixed

- **codemode:** wait for MCP servers that scripts name with dots or any case ([902fc0f](https://github.com/yannelli/pi-rust/commit/902fc0f7decf667094fad50aa032e93db8155a82))

## [0.12.79] - 2026-12-22

### Fixed

- **coding-agent:** run whole bash commands on Windows (upstream 4b9d057f0) ([65e71a3](https://github.com/yannelli/pi-rust/commit/65e71a3e6f43dc6efe2daa95a1a96dba7d7ea458))
- **js:** run require() of ES modules as Node does ([7e86a9b](https://github.com/yannelli/pi-rust/commit/7e86a9bf839b04d6bce4f6f45e747ced9f7fa22e))
- **extensions:** fail an extension whose MCP server name clashes with a registered one ([46c17c4](https://github.com/yannelli/pi-rust/commit/46c17c44d7e169ab037aa362f671337496024e01))

## [0.12.78] - 2026-12-21

### Changed

- **js:** compile extension modules on worker threads ([8e50d1e](https://github.com/yannelli/pi-rust/commit/8e50d1e66a754e9376a0207f9be74f7781563287))
- **js:** compile extension modules on worker threads ([cb7170d](https://github.com/yannelli/pi-rust/commit/cb7170dd0e9381bad244532046f52be092fb5862))

### Fixed

- compile extension modules on worker threads ([00bbc75](https://github.com/yannelli/pi-rust/commit/00bbc75ce6a6df953f5a293fbdd638adba69efa2))
- **extensions:** load user extensions once in projects with their own ([9f7a969](https://github.com/yannelli/pi-rust/commit/9f7a9697ed82691ba79f0a5eb4d482e441508959))
- **js:** report failed and circular module loads instead of crashing ([a851e4c](https://github.com/yannelli/pi-rust/commit/a851e4c19b9b0955520f41f881129940e47ad3c1))

## [0.12.77] - 2026-12-21

### Fixed

- **deps:** bump ruzstd to 0.9.1 (RUSTSEC-2026-0344) ([5e5941b](https://github.com/yannelli/pi-rust/commit/5e5941bc2db272562c2082e8f1d03652f47c1c28))
- **coding-agent:** keep the shell found on Windows while its file exists (upstream f710a8ba5) ([d5c13d3](https://github.com/yannelli/pi-rust/commit/d5c13d368c5d70b08ae6c0c9597f338db6cee018))
- **deps:** bump rusqlite to 0.44 in pi-durable and pi-js ([55a8618](https://github.com/yannelli/pi-rust/commit/55a8618201685043677c09fa6fc7cdcbc90e51be))

## [0.12.76] - 2026-12-21

### Fixed

- **coding-agent:** find Git Bash of git on PATH on Windows (upstream e8ee38887) ([13ec2bb](https://github.com/yannelli/pi-rust/commit/13ec2bb90897087f5002396db735c894a3b9e0be))

## [0.12.75] - 2026-12-21

### Fixed

- **sdk:** give DefaultResourceLoader a runtime when it has file extensions ([86b5629](https://github.com/yannelli/pi-rust/commit/86b56299349c6117d104a0520898b08476277cb8))

## [0.12.74] - 2026-12-21

### Changed

- **pi-js:** transpile extension modules on worker threads ([cd88902](https://github.com/yannelli/pi-rust/commit/cd88902ef4c5d9c3618eec9704fa22af107ecddd))

### Fixed

- **js:** resolve a "#" imports target as a package name ([1f5e368](https://github.com/yannelli/pi-rust/commit/1f5e368a37a4da307ee9c5d2a2135760a19a3017))
- **extensions:** load extensions once when the project needs a trust decision ([3467d4c](https://github.com/yannelli/pi-rust/commit/3467d4c5782a4d83a9c6b76ac9a9eeb1b518a397))

## [0.12.73] - 2026-12-20

### Added

- **ai,coding-agent:** add ultra, ultracode, and persistent thinking modes ([c7b6492](https://github.com/yannelli/pi-rust/commit/c7b6492a9687a5fd80cdb748b4c53d5b4d39e28f))

### Fixed

- **ai,coding-agent:** address the GPT-6.3 Astra review of the thinking modes ([6e1c27f](https://github.com/yannelli/pi-rust/commit/6e1c27f28c7ba39e96c83d496785e58a148ddba6))

## [0.12.72] - 2026-12-20

### Added

- **extensions:** add fullscreen layout slots for side panel and bottom bar ([7502fbf](https://github.com/yannelli/pi-rust/commit/7502fbf8962dc17fac9984ab2e95ad507c284b5c))

### Fixed

- **ai:** keep ACP updates that arrive with the prompt reply ([bf8187b](https://github.com/yannelli/pi-rust/commit/bf8187be448f865f34724201ecf19dbce616f55f))
- **sdk:** give DefaultResourceLoader a runtime when it has no extensions ([b74f9aa](https://github.com/yannelli/pi-rust/commit/b74f9aab2dcb575ffee24432edc0af5e844616cf))
- **extensions:** bound the side panel width and keep HStack heights ([2c96422](https://github.com/yannelli/pi-rust/commit/2c96422c3deb1ee96b789857b01ae6e56d97ea6b))

## [0.12.71] - 2026-12-20

### Fixed

- **session:** keep tool results deferred during model and tool restoration ([7a7cbf9](https://github.com/yannelli/pi-rust/commit/7a7cbf9a3b94d3d77688c87cc87a9720b6e1f3ae))

## [0.12.70] - 2026-12-20

### Added

- **extensions:** query saved custom-message IDs without loading history ([09b131f](https://github.com/yannelli/pi-rust/commit/09b131ffd306b1b8415643e436b0fe347a904de1))

### Fixed

- **ai:** keep root $defs in Anthropic non-strict tool schemas (upstream 4a6a58eb5) (#418) ([2b50383](https://github.com/yannelli/pi-rust/commit/2b50383673b33da3844107656d2d8eade1f4e755))
- **interactive:** let extensions set a header when quiet startup is on ([4317223](https://github.com/yannelli/pi-rust/commit/4317223fb1b9ff6ef16efb0d79cbb33906eca2df))
- **acp:** fill the stdin tty cache from main before the readers start ([3c497d3](https://github.com/yannelli/pi-rust/commit/3c497d3d93dd53de48260039a4f67f491cff421a))
- **session:** release unused typed tool results after loading history ([4c38a6a](https://github.com/yannelli/pi-rust/commit/4c38a6af2a780df23190c444d7d6591ac215131f))
- **extensions:** preserve structured MCP error data ([e1b9fb3](https://github.com/yannelli/pi-rust/commit/e1b9fb374acfbd02cef13cdac3dabdc5c53bc806))
- **rpc:** release replaced extension sessions ([bad3649](https://github.com/yannelli/pi-rust/commit/bad3649aeb559da1178878ed5b6ae059cb876eac))

## [0.12.69] - 2026-12-19

### Fixed

- **extensions:** load pi-claude-marketplace and pi-context-view ([695785c](https://github.com/yannelli/pi-rust/commit/695785c33754023f0eccb459e0122ed56b39b460))

## [0.12.68] - 2026-12-19

### Changed

- **extensions:** cross streaming deltas into and out of QuickJS as deltas ([c678c2c](https://github.com/yannelli/pi-rust/commit/c678c2cab342ca8763f2e3fece5bccfbe999c465))
- **js:** poll for a moment before waiting on the other thread ([a235b55](https://github.com/yannelli/pi-rust/commit/a235b55dcdcba5c462006c8fe077e08e66b1e564))
- **js:** pass primitives between Rust and QuickJS without JSON text ([3756540](https://github.com/yannelli/pi-rust/commit/37565407b9e0a743b2e7e035909b17ea7094b40b))
- **session:** keep the loop's transcript while it is the projection, and convert owned messages ([b7b38f4](https://github.com/yannelli/pi-rust/commit/b7b38f4fb3b286228aebc9fbbfc41078af32b80e))
- **tools:** start shell commands with posix_spawn ([c6dfb4e](https://github.com/yannelli/pi-rust/commit/c6dfb4ed753289462f45edea961c00751e88c501))
- **cli:** grow the descriptor table before threads start ([1d2e1e4](https://github.com/yannelli/pi-rust/commit/1d2e1e40def155e1e55d3055c9c8f2b7e460773c))
- **agent:** keep a run's stream and loop on one thread ([03e98e4](https://github.com/yannelli/pi-rust/commit/03e98e419dc45f1dcaf3e058fd8aca8e6fed578f))
- **stream:** share streaming partials and apply deltas in place ([2aa3256](https://github.com/yannelli/pi-rust/commit/2aa3256559b29e6e7ef5784328c8d33653b43a96))

## [0.12.67] - 2026-12-18

### Changed

- **read:** bound local text scans while preserving full-file metadata ([3ea9242](https://github.com/yannelli/pi-rust/commit/3ea9242ed2f7129e04eca706772740b0207c8c12))

## [0.12.66] - 2026-12-18

### Changed

- **stream:** keep observer and tool deltas compact until delivery ([2c8b3e6](https://github.com/yannelli/pi-rust/commit/2c8b3e6e6d95ddbf93423190db70e24ff8307d38))
- **session:** borrow provider and retry inputs and move selected history ([9e56573](https://github.com/yannelli/pi-rust/commit/9e565738b23d99379e5fa8c56c1ce35a428cb49b))
- **models:** retain shared catalogs for auth and completion lookups ([f84d66e](https://github.com/yannelli/pi-rust/commit/f84d66ee9b8745b141325678007e51bf69495903))
- **ai:** borrow unchanged provider histories and replay only when needed ([2281a7b](https://github.com/yannelli/pi-rust/commit/2281a7bf546271d600a1f46f30688eecdbbc8a98))
- **models:** share registry snapshots until mutation ([19b856f](https://github.com/yannelli/pi-rust/commit/19b856f2616feb5e2ded3f0a5bd23c7f5290a149))
- **musl:** avoid huge-page requests for sparse mimalloc arenas ([5b99e6f](https://github.com/yannelli/pi-rust/commit/5b99e6f94730ea35dbdc83dcfaedf0f67c25a721))
- **read:** select and truncate borrowed text without rebuilding the file ([145e1eb](https://github.com/yannelli/pi-rust/commit/145e1eb008aeec33c312396831f214b4d5343cbf))
- **stream:** queue deltas without growing snapshots and preserve eager setup ([a7d6f66](https://github.com/yannelli/pi-rust/commit/a7d6f66d71440b7013fb70d4e77510178a533297))
- **agent:** release request copies early and collapse owned transcripts in place ([ffead58](https://github.com/yannelli/pi-rust/commit/ffead5837cce50353ef7ae5507a5445ba0073856))
- **models:** reuse the composed catalog and stage only changed providers ([ada800b](https://github.com/yannelli/pi-rust/commit/ada800b421e9ee730f44155d673f1a781581059c))
- **session:** borrow history for compaction and skip ineligible cache snapshots ([b01b5f4](https://github.com/yannelli/pi-rust/commit/b01b5f4cef352b655eddd9de3203b962df271666))
- stream responses with fewer copies and one channel hop less ([3e1f416](https://github.com/yannelli/pi-rust/commit/3e1f4168a32032b52548fbc0fb9c37b1f2eebc1f))
- build the session context with one copy per message ([c216d05](https://github.com/yannelli/pi-rust/commit/c216d05bb226a712ba0323974350e64dec74a30b))
- use mimalloc as the allocator of musl builds ([4ffd3c2](https://github.com/yannelli/pi-rust/commit/4ffd3c2c26283885af10af2721f1b7fcf69f5db1))

## [0.12.65] - 2026-12-18

### Fixed

- **extensions:** silence process warnings in the extension host ([06fabec](https://github.com/yannelli/pi-rust/commit/06fabeceb02ea3708da235328bf49929e247f5a3))

## [0.12.64] - 2026-12-17

### Added

- **release:** publish Android builds for Termux on arm64 and x86_64 ([894c937](https://github.com/yannelli/pi-rust/commit/894c9375956a7e062561273faece6acd83ee39b4))

## [0.12.63] - 2026-12-16

### Changed

- **tui:** reuse offscreen chat rows in fullscreen mode ([325801b](https://github.com/yannelli/pi-rust/commit/325801bc413add8178ae6a47c8366ec8a77a6166))

## [0.12.62] - 2026-12-16

### Added

- **mcp:** answer extension results on the stateless revision (upstream 57310f8ce) ([3784107](https://github.com/yannelli/pi-rust/commit/378410796ac3898d35cdde8efc7fe275a717e6b9))

## [0.12.61] - 2026-12-15

### Changed

- **coding-agent:** memoize the zone-marked lines of user messages ([7350b42](https://github.com/yannelli/pi-rust/commit/7350b4272f9be1fab4066645b962fc7b53950b14))
- **tui:** reuse prepared lines of unchanged chunks in main-screen frames ([5ae8678](https://github.com/yannelli/pi-rust/commit/5ae8678fbee8cf140d409dd4a9bd1d5f7ab178d9))

## [0.12.60] - 2026-12-15

### Fixed

- **extensions:** send getTree to extensions as flat nodes ([e9c5e15](https://github.com/yannelli/pi-rust/commit/e9c5e153903126e85fe0853344faaf420a9abfb0))

## [0.12.59] - 2026-12-15

### Changed

- **js:** move host reply payloads into Node wire frames ([2559cc9](https://github.com/yannelli/pi-rust/commit/2559cc9ee7d9abb23035fa57bd25aa36ce96ca93))

## [0.12.58] - 2026-12-15

### Fixed

- **extensions:** give custom editors the extension autocomplete chain ([0b79013](https://github.com/yannelli/pi-rust/commit/0b79013b5a099286b8dcdf17a57a0bfaec202c23))

## [0.12.57] - 2026-12-15

### Added

- **ai:** send strict tools to Claude on GitHub Copilot (upstream c815a3dfe) ([4742f3a](https://github.com/yannelli/pi-rust/commit/4742f3a3b2aee86d39baf198cd9c5ad65d3fd973))

## [0.12.56] - 2026-12-15

### Added

- **ai:** keep the GitHub Copilot prompt cache across effort and tool changes (upstream d5b453814) ([9f418a9](https://github.com/yannelli/pi-rust/commit/9f418a9f4e2e50cb5422cfcb820d647e4c636def))

## [0.12.55] - 2026-12-14

### Fixed

- **ai:** pin Codex request effort to the initial selection (upstream a588a7bc4) ([c8d1363](https://github.com/yannelli/pi-rust/commit/c8d136381dec0a898d71b361e5fc2be379fc78b5))

## [0.12.54] - 2026-12-14

### Fixed

- **ai:** keep Codex prompt cache across thinking level changes (upstream fcc33744b) ([7ad5875](https://github.com/yannelli/pi-rust/commit/7ad5875807d62ae07653eabe07b87963381110f2))

## [0.12.53] - 2026-12-14

### Fixed

- **extensions:** report idle in ctx.isIdle() during agent_settled ([3abb5b1](https://github.com/yannelli/pi-rust/commit/3abb5b1291c0727b5f17b9bad26b0de4e2570dbb))

## [0.12.52] - 2026-12-14

### Added

- **mcp:** support the 2026-07-28 stateless revision (upstream 981a5ee96) ([17537e7](https://github.com/yannelli/pi-rust/commit/17537e7d60e8302d0d7ec8d2af6a02f8a7d94f6f))

## [0.12.51] - 2026-12-14

### Fixed

- **ai:** send Codex system prompt as leading developer item (upstream edfe6b2ef) ([7893b78](https://github.com/yannelli/pi-rust/commit/7893b782fd2396a39654c80f2569752f252e4134))

## [0.12.50] - 2026-12-13

### Fixed

- **ai:** send strict on GitHub Copilot Responses tools (upstream e5c01ca6c) ([dfefd2f](https://github.com/yannelli/pi-rust/commit/dfefd2fb11c4020d4125330018fe6e80dbd2f703))

## [0.12.49] - 2026-12-13

### Fixed

- **extensions:** enable slash command autocomplete in custom editors ([e79dd74](https://github.com/yannelli/pi-rust/commit/e79dd744696aec8a324c05741379095b39603a36))

## [0.12.48] - 2026-12-12

### Added

- **ai:** add GPT-6.3 Astra (upstream 03808d77c) ([a1fe028](https://github.com/yannelli/pi-rust/commit/a1fe028c63af6deb822369f0072764bf11801d98))

## [0.12.47] - 2026-12-11

### Fixed

- **agent:** answer every tool call when a batch is aborted (upstream 4438c58ba) ([c0842cc](https://github.com/yannelli/pi-rust/commit/c0842ccff78f3551744425d6b2b69cc5884141e2))
- **ai:** send session-id instead of session_id on OpenAI Responses (upstream c5d397835) ([c33f1a8](https://github.com/yannelli/pi-rust/commit/c33f1a839fc4bdbcddd75d8074cc225e6d9e3588))
- **ai:** remove legacy marker from OpenAI Codex provider name (upstream 36142c1c7) ([988bc47](https://github.com/yannelli/pi-rust/commit/988bc47bfe4957d70e9f5bff9a4b537271253c41))
- **ai:** keep Codex WebSocket continuation when max output tokens change (upstream b9aae3596) ([bc4b0c3](https://github.com/yannelli/pi-rust/commit/bc4b0c38e64818bc4fc8645638d6d28b81c2fba7))
- **ai:** match request_too_large only as a complete identifier (upstream 32c7f6d7b) ([0a3fe5c](https://github.com/yannelli/pi-rust/commit/0a3fe5cbd7cded139d2a0498e60c455576cf48a0))
- **ai:** retry upstream SSE stream failed gateway errors (upstream e67240c1f) ([6aace0e](https://github.com/yannelli/pi-rust/commit/6aace0e5a872aa1f427cb101cb68ff2c937f3edd))

## [0.12.46] - 2026-12-11

### Fixed

- **ai:** retry native Google MALFORMED_RESPONSE stops (upstream db5ee1b18) ([e9817ea](https://github.com/yannelli/pi-rust/commit/e9817ea87e5409810314eb71f173668b58e65503))
- **ai:** retry Bedrock "Too many tokens" throttling (upstream 84975815b) ([33bb12c](https://github.com/yannelli/pi-rust/commit/33bb12ce84084cff17d10a65f131b3b8d07f20d6))
- **ai:** detect OpenCode Go body size limit as context overflow (upstream e2e8a4fb2) ([95e383b](https://github.com/yannelli/pi-rust/commit/95e383b3779373bcc8931cca942070a60130e082))
- **ai:** keep URL-safe base64 Google thought signatures on replay (upstream 5531da4d6) ([3b6694f](https://github.com/yannelli/pi-rust/commit/3b6694ff9a1f3bfa87da058808c33a57a494db2f))

## [0.12.45] - 2026-12-10

### Fixed

- **pi-js:** read and close inherited descriptors through fs like node ([531b161](https://github.com/yannelli/pi-rust/commit/531b1611e4393cfca8c0066e478632477440de9e))
- **extensions:** keep ctx.model the same object until the model changes ([34086cb](https://github.com/yannelli/pi-rust/commit/34086cb1ca1b1261f03357c40c3d24aeaaf52282))
- **pi-js:** run the host binary when a self-spawn is not a node command line ([b518bfc](https://github.com/yannelli/pi-rust/commit/b518bfc1c42163791b846a314e77e8837e465e8e))

## [0.12.44] - 2026-12-09

### Fixed

- **acp:** wait past the stale period for the session map lock ([ef24b33](https://github.com/yannelli/pi-rust/commit/ef24b33d63a31ed12356f340448dd0f8abcf29fd))

## [0.12.43] - 2026-12-09

### Added

- **sdk:** add agent.beforeToolCall and getToolDefinition to child sessions ([d7f53a4](https://github.com/yannelli/pi-rust/commit/d7f53a4f4e62d9a8d2b18a2e7af483fb89bf0588))
- **sdk:** add extensionRunner hasHandlers and emit to child sessions ([153f567](https://github.com/yannelli/pi-rust/commit/153f567d4813c011e4da5277177664310fb5f7c9))

### Fixed

- **sdk:** skip members a dropped child session cannot read at dispose ([4eee09a](https://github.com/yannelli/pi-rust/commit/4eee09a20762084f27e64240c611192ddb8d999a))
- **sdk:** keep identity and transcript reads after a child session is disposed ([52b1f80](https://github.com/yannelli/pi-rust/commit/52b1f80774293d83fe4f02f7ad5e5d9bb188b97b))

## [0.12.42] - 2026-12-09

### Added

- **sdk:** bindExtensions and sessionStartEvent for child sessions ([9c724b3](https://github.com/yannelli/pi-rust/commit/9c724b3dcc73543aa0ec87ee1115e323899ab458))

### Changed

- **extensions:** cache the own-session branch instead of re-reading it ([8d195fe](https://github.com/yannelli/pi-rust/commit/8d195fe463f6b2e1412b60436ed153479c7c2ca8))
- **extensions:** wrap the stored entry instead of re-serializing it ([38d81eb](https://github.com/yannelli/pi-rust/commit/38d81eb6bba85255e9b11b89a9f8d0ce8c011e13))

### Fixed

- **sdk:** keep before_agent_start edits from factory handlers ([f831d4a](https://github.com/yannelli/pi-rust/commit/f831d4a09f1598fddedeb6319a46b7a1c3cb97b5))
- **sdk:** leave unsupported AgentSession members undefined ([d2d0fc5](https://github.com/yannelli/pi-rust/commit/d2d0fc59b9923a77d2d305e1f74920530dbf3e8a))
- **js:** report EPERM and EINVAL from process.kill on Unix ([a04c60b](https://github.com/yannelli/pi-rust/commit/a04c60b4dc578995d15b9d91521ca4fc8f76e435))
- **extensions:** take the leaf from the same read as the entries ([97be3e1](https://github.com/yannelli/pi-rust/commit/97be3e183d6076cc67b1821f09d888d3eae77d21))
- **extensions:** read the leaf from Rust on each branch read ([f6e70a3](https://github.com/yannelli/pi-rust/commit/f6e70a3d402938e986abc4ad3bff9ea9b006997e))
- **node-backend:** accumulate frames in an array instead of rescanning ([3e67c8a](https://github.com/yannelli/pi-rust/commit/3e67c8a1d2cbe5cc6ef23281432e255e8bba2499))
- **js:** cache stdin TTY before the RPC reader takes the handle ([e0d591b](https://github.com/yannelli/pi-rust/commit/e0d591bb368794b7517c8fe65308a206ac1e048c))
- **llama:** use upstream default server URL ([1366440](https://github.com/yannelli/pi-rust/commit/1366440251bc3ffb5d33127e775dfacdf5b04f65))

## [0.12.41] - 2026-12-02

### Added

- **extensions:** give component factories tui.mode ([5fad814](https://github.com/yannelli/pi-rust/commit/5fad8148d422516071a65e9367959858544dd53c))
- **acp:** set the session map path with PI_ACP_SESSION_MAP and lock it while writing ([f6c2785](https://github.com/yannelli/pi-rust/commit/f6c2785293969b99bc3c331c3709f1e2d4c6a9c3))

### Changed

- **env:** validate UTF-8 by blocks with rules that their lead bytes allow ([e5ab0d8](https://github.com/yannelli/pi-rust/commit/e5ab0d859b8e4facd07c7306bae22d70a8d72520))
- **env:** decide blocks with f5..ff bytes without the 4-byte rules ([549a373](https://github.com/yannelli/pi-rust/commit/549a3733a5f472fe6a0e344f19439d849d16de7f))
- **env:** validate without vector code through a 32-bit shift DFA ([895a7c4](https://github.com/yannelli/pi-rust/commit/895a7c4774c545d61c569ab847442c1b6c9320d3))
- **env:** check windowed exec output with the chosen UTF-8 validator ([7ab6562](https://github.com/yannelli/pi-rust/commit/7ab65628e89182ffe4e8a19956ee8f5f7927992a))
- **env:** validate long UTF-8 input with a vector kernel when it beats std ([88e4e09](https://github.com/yannelli/pi-rust/commit/88e4e09e3d7b8a35ddabee698bfc31a2ff2f7962))
- **env:** accept valid exec output payloads with str::from_utf8 on the host ([a1813e9](https://github.com/yannelli/pi-rust/commit/a1813e977ddb2a8a60b10031ec83428d24182ad3))
- **env:** send exec output without a window as raw bytes ([eafca19](https://github.com/yannelli/pi-rust/commit/eafca194ffcb018459fe6aa53eda8e0882bce227))
- **env:** keep daemon exec output as bytes through the output window ([fc6c05e](https://github.com/yannelli/pi-rust/commit/fc6c05e4d6cf59083d17ed981a5258f80980b148))
- **env:** measure line scan blocks without a selection edge whole ([18baecb](https://github.com/yannelli/pi-rust/commit/18baecbda94c3f1e79d0e484b38102b4299d6808))
- **env:** count output newlines a word at a time ([c7d48dd](https://github.com/yannelli/pi-rust/commit/c7d48ddf937fad1112dc0d7adc58185376fb1539))

### Fixed

- **ai:** keep a lock that another process takes while pi checks it for staleness ([7cdd9cf](https://github.com/yannelli/pi-rust/commit/7cdd9cf84635821e16b8c04d901f6ec8a3576091))
- **js:** build on FreeBSD by letting libc infer argument types (#322) ([569aeb0](https://github.com/yannelli/pi-rust/commit/569aeb0b2fedef6a918dea6ef697af8b31280d84))
- **packages:** retry the marketplace lock while Windows deletes the old one ([e3d83d3](https://github.com/yannelli/pi-rust/commit/e3d83d3365a958e8a7599587211481d16476f227))
- **js:** treat signal 0 as a liveness check on Windows ([7f57966](https://github.com/yannelli/pi-rust/commit/7f57966903014bc9d5d07b8bd7f389e0fc311678))
- **js:** import JSON files without an import attribute on the Node backend ([89b2f71](https://github.com/yannelli/pi-rust/commit/89b2f71c18ea176a28aa297aed8b318dbe33400d))
- **tui:** keep /clear out of the follow-up queue ([1ee4f27](https://github.com/yannelli/pi-rust/commit/1ee4f278ab11f0384315f98466262d6982ee290e))
- **tui:** let an extension's /clear replace the built-in one ([ecf8e05](https://github.com/yannelli/pi-rust/commit/ecf8e052923f33df072a08244f09bb1ed1ba7c79))
- **tui:** restore the /clear command ([f1a80db](https://github.com/yannelli/pi-rust/commit/f1a80db9f64c4588d466ec4b354281e62140bfe1))

## [0.12.40] - 2026-11-25

### Added

- **coding-agent:** report the upstream pi version as VERSION and add PI_RUST_VERSION ([6aabaac](https://github.com/yannelli/pi-rust/commit/6aabaacb8b241ee751ee8ccf3ae67655d9b49411))
- **schema,agent:** coerce and explain tool arguments like pi-schema ([feeaaf8](https://github.com/yannelli/pi-rust/commit/feeaaf811caa5cf9906b16b27857b90c8aefedc5))
- **coding-agent:** let ctx.ui.custom() overlays report blocked program status (upstream 7f47a2ed0) ([2772e83](https://github.com/yannelli/pi-rust/commit/2772e835ea27e97b46650b0874c9d57215b91afb))
- **sdk:** run customTools, built-in extension factories, and DefaultPackageManager ([216e89a](https://github.com/yannelli/pi-rust/commit/216e89aa3b9597dec7fb2859a458f5b322640e5d))
- **extensions:** register upstream Provider objects with auth, streaming, and model refresh ([4eca56b](https://github.com/yannelli/pi-rust/commit/4eca56be92e4d58eeb5b958652ae351c08e578e2))
- **js:** add crypto.X509Certificate and tls getPeerX509Certificate ([b1aacda](https://github.com/yannelli/pi-rust/commit/b1aacda42925621cdf5a1d4f7e75e457e2b92c1b))
- **js:** implement Web Crypto SubtleCrypto on QuickJS ([e32b156](https://github.com/yannelli/pi-rust/commit/e32b1563375066df6dff95902206486b25ea9434))

### Fixed

- **extensions:** run prepareLoadout hooks before each request, outside the session locks ([f2dff4a](https://github.com/yannelli/pi-rust/commit/f2dff4a4740fd200f42856a52218b5523a5168d7))
- **coding-agent:** keep tool preview text readable across terminal themes (upstream 562da75f9) ([81b34e1](https://github.com/yannelli/pi-rust/commit/81b34e1abbded4a17af8bbaa0f8b917c72ac69ad))
- **coding-agent:** keep restored MCP tools when an extension hides only its own tool (upstream 3345c2925) ([4a4fa0e](https://github.com/yannelli/pi-rust/commit/4a4fa0ede600687dc4bfc20b011e609235a04b0e))
- **coding-agent:** report pi.events handler errors like other extension errors (upstream 18e99051b) ([62865ec](https://github.com/yannelli/pi-rust/commit/62865ecb9be6a1d0dc8fb6bf560adae135a97e3c))
- **coding-agent:** report signal-terminated pi.exec commands as failed (upstream a83b75a07) ([6ca05e0](https://github.com/yannelli/pi-rust/commit/6ca05e061d584fe610f4e5f15a28cfffa65eafa6))
- **coding-agent,tui:** stop temp file write failures from crashing pi (upstream 943a99e3c) ([21cfec1](https://github.com/yannelli/pi-rust/commit/21cfec153795baf3d6e1b031d2705988b20338d0))
- **coding-agent:** report blocked status for startup dialogs and add blockedKind (upstream 27a40ea2a, upstream 642a705e1) ([ae825b1](https://github.com/yannelli/pi-rust/commit/ae825b1d0d4c6bb8ddc8c302fc3d76fc80700ccf))
- **coding-agent:** remove all extension overlays on /reload and session switch (upstream 80d4d3c86) ([10b944d](https://github.com/yannelli/pi-rust/commit/10b944dfd1d6bb059a98ec007b88562e33cd35eb))
- **js:** load files that start with a hashbang or contain raw NUL characters ([d61974b](https://github.com/yannelli/pi-rust/commit/d61974b5e70ec0de487a9b959e6eebbdffecfec0))
- **js:** settle dynamic imports of a module that waited for top-level await ([fbaffbf](https://github.com/yannelli/pi-rust/commit/fbaffbfb6e1d42cdbd038bdf84f3bc9b69c1d442))

## [0.12.39] - 2026-11-24

### Fixed

- **auth:** save a token refresh that a replaced session started before exit ([992f448](https://github.com/yannelli/pi-rust/commit/992f44824f61e9763dab3aa7436d9d8aa24a5c98))

## [0.12.38] - 2026-11-24

### Fixed

- **catalog:** leave an expiring OAuth login alone during a model refresh ([63b03ad](https://github.com/yannelli/pi-rust/commit/63b03adf49850b25cef08a368d88638ec00f0a11))
- **auth:** wait for an OAuth refresh in progress before exit (upstream b2cb62923) ([6ddf2b0](https://github.com/yannelli/pi-rust/commit/6ddf2b0d63a4d010d00447432cf31bc9e647845a))

## [0.12.37] - 2026-11-24

### Added

- **ai:** fast mode for openai, xai, claude fable 5.2, and cursor claude models ([b229937](https://github.com/yannelli/pi-rust/commit/b2299373c036defe95f2f4f890aaf70b9e4cf16a))

## [0.12.36] - 2026-11-23

### Added

- **mermaid:** render Gantt charts and git graphs ([59cf181](https://github.com/yannelli/pi-rust/commit/59cf181ae0a0eff75aab40a48af3b1cfdbb08769))

## [0.12.35] - 2026-11-23

### Fixed

- **ai:** retry "request rate increased too quickly" errors (upstream 0888fd79a) ([157e3da](https://github.com/yannelli/pi-rust/commit/157e3da8fbb87547937f007a6cfddaa4e2fcb1c2))
- **ai:** retry more temporary provider failures (upstream a00a5048d) ([0da46b5](https://github.com/yannelli/pi-rust/commit/0da46b5817dab8f00d22739edbf7e217b36dbebb))
- **ai:** retry gateway provider-unavailable and partial-response errors (upstream 25190b72c) ([52e8b08](https://github.com/yannelli/pi-rust/commit/52e8b082429a9aeb7d0558d03d1987f512e5695c))
- **ai:** retry Cloudflare 525 errors (upstream fb62c069b) ([809e29d](https://github.com/yannelli/pi-rust/commit/809e29d8c88e1ecad1b5892ad72ac6978b5dff62))
- **ai:** recover from the Codex websocket 60-minute connection limit (upstream bb1a2b354) ([3273013](https://github.com/yannelli/pi-rust/commit/327301364e0ce4ec0ef9978d9128ea3dd84f8c46))
- **ai:** retry provider errors that report only a Node socket error code (upstream 4699b5b26) ([8890d07](https://github.com/yannelli/pi-rust/commit/8890d0710f53ae632c5f8f054d344a00bbadd51d))
- **ai:** retry provider errors reading "Connection closed." (upstream 9b88b94e2) ([bca8bbd](https://github.com/yannelli/pi-rust/commit/bca8bbd74b869fe50b393e07b91e0023a8826a13))
- **ai:** retry streams cut short after the reply had begun (upstream 566344046) ([8921848](https://github.com/yannelli/pi-rust/commit/89218486401e1c8122f932d905e90474eaf68042))

## [0.12.34] - 2026-11-23

### Fixed

- **ai:** keep the cause when a response stream breaks off ([bda3d45](https://github.com/yannelli/pi-rust/commit/bda3d4596de406197fdf35f9182163d4037afc12))
- **ai:** retry Codex WebSocket connections dropped mid-reply ([ea9eb57](https://github.com/yannelli/pi-rust/commit/ea9eb5738893c00113d56f7a4b9f3262cf354bfc))
- **ai:** retry dropped connections and cut response streams ([27b4e44](https://github.com/yannelli/pi-rust/commit/27b4e444054a7c9f36f3ca21d3283634897ea030))

## [0.12.33] - 2026-11-23

### Fixed

- **shell:** run shell commands in a new session without pi's terminal ([6546c4c](https://github.com/yannelli/pi-rust/commit/6546c4cb4ba064d915d17c48f06efa8d72c8fd08))

## [0.12.32] - 2026-11-23

### Fixed

- **mcp:** accept server names with spaces and other characters ([1484e9e](https://github.com/yannelli/pi-rust/commit/1484e9e58d26e07e3171b0ac71d0f68accb4222f))

## [0.12.31] - 2026-11-23

### Changed

- **markdown:** reuse stable blocks during Mermaid streaming ([3fb731f](https://github.com/yannelli/pi-rust/commit/3fb731f6c197a566ae00d2676a396543e903d3a7))
- **env:** decode split UTF-8 without copying the next chunk ([e00f141](https://github.com/yannelli/pi-rust/commit/e00f14144145443490ce010fa47057b275b20495))

### Fixed

- **rpc:** answer commands that wait for extensions before exiting at end of input ([5eb4a09](https://github.com/yannelli/pi-rust/commit/5eb4a09a88392586e6a2c0aebdd469824b6cf9dd))
- **coding-agent:** send startup extension dialogs after the RPC or ACP client is ready ([8c3d4ae](https://github.com/yannelli/pi-rust/commit/8c3d4aef0b15d084c6b9f301078f0ed578886eb4))
- **ci:** quote the Windows test filter in the workflow ([3c55b33](https://github.com/yannelli/pi-rust/commit/3c55b3342f1b42ba1c3f6a5150686adbe0a23d9b))
- **tui:** restore Windows console modes after extension crashes ([f179ec3](https://github.com/yannelli/pi-rust/commit/f179ec34ecadc6aae212d04535be81de0ac3e198))

## [0.12.30] - 2026-11-22

### Changed

- **js:** keep built-in modules out of the Node backend's disk cache ([0dfa6ae](https://github.com/yannelli/pi-rust/commit/0dfa6ae8c42c07df29b0e3db5958bfe707feb948))

### Fixed

- **coding-agent:** ask for the share service at the first /share, not at startup ([58fe6fb](https://github.com/yannelli/pi-rust/commit/58fe6fbd5a21be5ff18c2330e55c7af7361f4205))
- **tui:** resolve `..` in @ paths against a Windows working directory ([2ded4ac](https://github.com/yannelli/pi-rust/commit/2ded4ac4f9f5961ff1a5a58f0aeb31f363c6529d))
- **packages:** keep package manager output off the protocol streams ([98ef52d](https://github.com/yannelli/pi-rust/commit/98ef52d34b89134582a0ed51761cc2da109197ad))
- **js:** let fchmod change the mode through a read-only descriptor on Windows ([86cd2b8](https://github.com/yannelli/pi-rust/commit/86cd2b8b60bf43edbf9268e5738ffbf943c236c0))

## [0.12.29] - 2026-11-22

Maintenance release.

## [0.12.28] - 2026-11-22

### Added

- **coding-agent:** set expiry and visibility for pi-rust.com shares ([e9a73c5](https://github.com/yannelli/pi-rust/commit/e9a73c55fc5ed8e3a8d98b753959d308a5f237f0))
- **coding-agent:** ask on first run whether /share uses pi-rust.com or pi.dev ([f598312](https://github.com/yannelli/pi-rust/commit/f59831240df7d387b4609e7765841976157f4916))

### Fixed

- **coding-agent:** default /share to pi.dev as upstream pi does ([513be8a](https://github.com/yannelli/pi-rust/commit/513be8a01554ef6c1bbc5d266e458a7bda009f01))

## [0.12.27] - 2026-11-22

### Added

- **coding-agent:** share sessions on pi-rust.com ([952d39f](https://github.com/yannelli/pi-rust/commit/952d39fdfc1be47fb40028f159bbb897a0cc07c1))
- **coding-agent:** choose how provider requests identify pi-rust ([c37dd23](https://github.com/yannelli/pi-rust/commit/c37dd23848a58619d94194b7f764eec067a63580))
- **coding-agent:** report install telemetry as off by default to extensions ([5ee12ba](https://github.com/yannelli/pi-rust/commit/5ee12ba81813e98b7e70c3040806c6241dc54bd1))
- **catalog:** read the model catalog from pi-rust.com instead of pi.dev ([80fe75f](https://github.com/yannelli/pi-rust/commit/80fe75f42b07bf5270a58dfc7d66355b5a8a56db))
- **coding-agent:** send opt-in install telemetry to pi-rust.com, off by default ([bee171e](https://github.com/yannelli/pi-rust/commit/bee171ebc589c6eda33f37bc74b383d7cf6ce01c))
- **js:** replace Hickory with a scoped DNS resolver ([923837b](https://github.com/yannelli/pi-rust/commit/923837b48488050f1b1cd1fee335fbbbf66fcf3e))

### Fixed

- **embedded:** wait for running callbacks in pi_embedded_free ([15a62e0](https://github.com/yannelli/pi-rust/commit/15a62e026f5941d07f4a7ca8cd997d332fe470c2))
- **extensions:** load packages passed to pi -e and fix extension SDK gaps ([8085589](https://github.com/yannelli/pi-rust/commit/80855896dea2d9c3558809c04444c445054c9ac0))
- **js:** launch DNS utilities from verified Windows drive paths ([1f510e5](https://github.com/yannelli/pi-rust/commit/1f510e594a03dfc85c93f1f49baf4ef1c5e1e097))
- **js:** harden DNS queries and system resolver discovery ([758335a](https://github.com/yannelli/pi-rust/commit/758335aaf69bb0bf5883f1ad6378275e1cd70262))
- **js:** match Node DNS replies and resolver failover ([f80217e](https://github.com/yannelli/pi-rust/commit/f80217e511970dc92ca9e8b3b5bd62128923c07c))
- **js:** discover active macOS DNS servers ([7fb2da7](https://github.com/yannelli/pi-rust/commit/7fb2da7be00c93b5afb6f661923e7edf4797f9a2))

## [0.12.26] - 2026-11-22

### Changed

- **tui:** build vt100 only for tests behind a testing feature ([fe1b431](https://github.com/yannelli/pi-rust/commit/fe1b4312df5f725665a0b17cd0e3827d00921609))

### Fixed

- **js:** move node:crypto RSA to rsa 0.10 and match Node 22 RSA errors ([a2c5da9](https://github.com/yannelli/pi-rust/commit/a2c5da9df62868b7e5b7acfeaa678587d8ca3c9c))

## [0.12.25] - 2026-11-22

### Added

- **extensions:** let generateDiffString and generateUnifiedPatch take contextLines ([9d8a2ec](https://github.com/yannelli/pi-rust/commit/9d8a2ec9fe0cc0857ce4796e7902570f57b080b3))

### Changed

- **diff:** write diff and patch lines without the format machinery ([56bd35e](https://github.com/yannelli/pi-rust/commit/56bd35e81797a874a88ee3f36fc71856245c3a73))
- **diff:** find line changes on byte offsets and line ids ([e6b7698](https://github.com/yannelli/pi-rust/commit/e6b76980cf44a3437444c70667baf85434fdb76a))
- **diff:** keep the last run of a search path out of the arena ([3876d3d](https://github.com/yannelli/pi-rust/commit/3876d3d57cc1e9e176f6c5f97f573bec4042741e))
- **diff:** tokenize words in one pass ([a69d523](https://github.com/yannelli/pi-rust/commit/a69d52316b895f25ff4ce252f5502557b950dffb))
- **diff:** take the line-number width from the line tokens ([6d0afde](https://github.com/yannelli/pi-rust/commit/6d0afde0d71a827e06fbefb3be8e10cae6146499))

### Fixed

- **diff:** report upstream jsdiff version changes ([3f85d1b](https://github.com/yannelli/pi-rust/commit/3f85d1bb981a48ba1f476fe3949dc03465e6c832))
- **diff:** run edit diffs and live previews off the caller thread ([887c7d9](https://github.com/yannelli/pi-rust/commit/887c7d9f8adb30333412dace656fdb5216cb0929))
- **diff:** hash line ids with the std hasher and fall back on huge inputs ([d2eb952](https://github.com/yannelli/pi-rust/commit/d2eb952ee54628442fb68b4389b756c0cebe6fd5))
- **edit:** replace similar with a port of jsdiff ([d592349](https://github.com/yannelli/pi-rust/commit/d592349287e273fa5c2f96ee5fbaf9ce7943458c))

## [0.12.24] - 2026-11-21

### Fixed

- **extensions:** keep registering provider objects that carry a string api ([a9086b1](https://github.com/yannelli/pi-rust/commit/a9086b1978d31caa7da85e8c28e338091a5c89c1))
- **tui:** stop long markdown paragraphs from panicking or rendering blank ([3e0bc96](https://github.com/yannelli/pi-rust/commit/3e0bc967959c7ba5043291d8a7ddbb355dce4da6))
- **extensions:** report provider objects in registerProvider as unsupported ([5ceab7c](https://github.com/yannelli/pi-rust/commit/5ceab7c18b3bbc6704e1010f3fbb0bee72a8cb4d))
- **extensions:** give AgentSession.prototype the upstream public methods ([5ae9fb6](https://github.com/yannelli/pi-rust/commit/5ae9fb6d77c068ff25649988c2c29edea2d48d85))
- **extensions:** re-export the default exports of typebox, typebox/compile, and typebox/value ([a27f3c5](https://github.com/yannelli/pi-rust/commit/a27f3c55d0e0ce42fbbcc949c01216d14a33cb57))
- **extensions:** let built-in tool factories run during and after loading ([1d65288](https://github.com/yannelli/pi-rust/commit/1d652888ebd05f8b2f182c64f39620709dace0a1))
- **pi-js:** define the File global, as Node 20 and later do ([82ba783](https://github.com/yannelli/pi-rust/commit/82ba7838e37791013748944701f5ab8ccccdb131))

## [0.12.23] - 2026-11-21

### Added

- **coding-agent:** send /bug reports to pi-rust.com instead of upstream ([2e63d36](https://github.com/yannelli/pi-rust/commit/2e63d36a490ce32f29507ce0681d020f0d4884a9))

## [0.12.22] - 2026-11-21

### Added

- **extensions:** let session_before_compact set customInstructions ([cc19fa4](https://github.com/yannelli/pi-rust/commit/cc19fa4a38332c7eb576a36b83916d4a324ddb8d))

### Fixed

- **extensions:** keep an earlier compaction under an instructions-only session_before_compact result ([2b88685](https://github.com/yannelli/pi-rust/commit/2b886857399ada77c067caf0b42b12c096fd3326))

## [0.12.21] - 2026-11-20

### Changed

- **tui:** reuse rendered lines across frames in fullscreen mode ([f1470cd](https://github.com/yannelli/pi-rust/commit/f1470cd6c098923c36daf44b3fc46677167521cd))

## [0.12.20] - 2026-11-19

### Fixed

- **rpc,acp:** list the skills extensions discover in slash commands ([cf4c474](https://github.com/yannelli/pi-rust/commit/cf4c474415bd3e6cf94374fa6d1d187033c9d565))

## [0.12.19] - 2026-11-19

### Changed

- keep the context usage that native extensions read with every event ([3e65525](https://github.com/yannelli/pi-rust/commit/3e655251adf214d716ffa5eab4bce142b2660933))
- **extensions:** native extensions get the boundary context when they ask for it ([29c1d28](https://github.com/yannelli/pi-rust/commit/29c1d281fcf4be3d685af4ba1c4516607f9d6826))
- **extensions:** build the turn_end context only for handlers that read it ([0713613](https://github.com/yannelli/pi-rust/commit/0713613c915d2688c9c8d1dc3510ed761d96693d))

## [0.12.18] - 2026-11-19

### Added

- **acp:** describe the thinking levels of each model in its _meta ([1f24917](https://github.com/yannelli/pi-rust/commit/1f24917d960004ef47a14a9bdd3a5eaa606115fa))
- **acp:** give pi's notices and each assistant message their own message id ([045b069](https://github.com/yannelli/pi-rust/commit/045b069f969f4870cbbb3eb32c7eec2d95bf05ac))
- **acp:** connect the HTTP MCP servers a client sends ([79378fe](https://github.com/yannelli/pi-rust/commit/79378feb51a9e3db6eac757647c4b1d19fe9bf18))

### Fixed

- **acp:** keep the other sessions of a connection open, and support session/close ([c8a1578](https://github.com/yannelli/pi-rust/commit/c8a157861f157917fbf72c313eb77a832fa74e34))
- **acp:** leave extension questions to the user and show their message ([37fcdc2](https://github.com/yannelli/pi-rust/commit/37fcdc2f028dd8743f96f749aba0660670b2a51d))
- **acp:** name the problem in the message of invalid params errors ([48b5d4d](https://github.com/yannelli/pi-rust/commit/48b5d4d380b7c101a1bcb7a64109e5e2fc59bd6a))
- **acp:** replace the session map atomically and keep the id of unprompted sessions ([33ba82d](https://github.com/yannelli/pi-rust/commit/33ba82db3ec7a2b4a3a32a240bad2ebd9929bc7b))
- **acp:** show bash commands, output, and exit codes in clients without Zed terminals ([b43e226](https://github.com/yannelli/pi-rust/commit/b43e226f4988a4137ef51179a1ebfb90b4e5027c))
- **acp:** fail the prompt when its run ends with a model error ([2f3da17](https://github.com/yannelli/pi-rust/commit/2f3da17d640810fec520c8be236b9626d1cf834d))
- **acp:** end a turn only with the run it started or joined ([a948e5b](https://github.com/yannelli/pi-rust/commit/a948e5beba6eb24e01f53d4041f0313881d49247))
- **acp:** join a run pi started itself and report rejected prompts ([985e640](https://github.com/yannelli/pi-rust/commit/985e6402c0d62b37ce9ca35b2263fbcf263da131))
- **coding-agent:** send prompt_result when a command's prompt starts no run ([a73dddd](https://github.com/yannelli/pi-rust/commit/a73dddd642192570cad74254e36bc7d929c067b7))
- **coding-agent:** run extension commands before RPC built-in commands ([88ce9c6](https://github.com/yannelli/pi-rust/commit/88ce9c6c9239248828e920f427a60842557851fa))
- **coding-agent:** leave display out of custom messages that do not set it ([ddbc0d4](https://github.com/yannelli/pi-rust/commit/ddbc0d4f7e35733dda383a47099bd3a3245bb2a6))
- **coding-agent:** report agentInvoked for commands that send a prompt ([40f5e70](https://github.com/yannelli/pi-rust/commit/40f5e703b44d9d3ffaf73ca996ba7249dcde7683))
- **coding-agent:** keep the default model on RPC set_model and cycle_model ([7542d61](https://github.com/yannelli/pi-rust/commit/7542d61b3cc7761f8fc59257bdca91ab6a877e46))
- **coding-agent:** keep the message_end objects in getEntries() entries ([0004f9c](https://github.com/yannelli/pi-rust/commit/0004f9c587954598d61c19bfbfb31e37edbaa73e))

## [0.12.17] - 2026-11-19

### Added

- **tui:** Ctrl+Enter interrupts the agent and sends the queued and typed messages now ([683fbe9](https://github.com/yannelli/pi-rust/commit/683fbe9b79f462fdcc7a17358e7916e8036ba3c5))

### Fixed

- **coding-agent:** answer abort within two seconds and keep run events in order ([0bb835f](https://github.com/yannelli/pi-rust/commit/0bb835fc9995922cc26c23efb57402b1514497d7))

## [0.12.16] - 2026-11-18

### Added

- **ai:** add GPT-6 Cyber and GPT Image 2.6 from upstream model data ([86eacf0](https://github.com/yannelli/pi-rust/commit/86eacf08076af1987952c4ba36a895c2d95d2a59))
- **ai,coding-agent:** add GPT-6.2 Astra and GPT-6.2 Sol (upstream e56d35ce5, upstream cead615b4) ([0aa80e6](https://github.com/yannelli/pi-rust/commit/0aa80e66f9e3c4cf015ad7153f9c00cf0db026aa))

### Fixed

- **ai:** use the Azure context window and price tier for GPT models (upstream b317575fd, upstream ea1cfcc4c) ([970d6ae](https://github.com/yannelli/pi-rust/commit/970d6ae52864fc6e82194968ccebc9515f0f170e))

## [0.12.15] - 2026-11-17

### Fixed

- **tui:** read the editor border color while the editor renders ([20fd832](https://github.com/yannelli/pi-rust/commit/20fd8328b66a7b2a4e8516410b426311fbae8a55))

## [0.12.14] - 2026-11-15

### Added

- **ai:** add Claude Mythos 5.2 to the anthropic catalog ([7d4bd2d](https://github.com/yannelli/pi-rust/commit/7d4bd2d38eed6c2b7948dcb598dca1e9c794ab05))
- **ai:** add Claude Fable 5.2 (upstream 0d1793c2b) ([2953906](https://github.com/yannelli/pi-rust/commit/2953906200cdf24d4e27c072d1356ed85ff8408a))

### Fixed

- **extensions:** implement SDK parseArgs ([324f96f](https://github.com/yannelli/pi-rust/commit/324f96f8dd7407d98b5bdeaa1c98085d791b522c))
- **ai:** update reported Claude Code version (upstream a05e3a077) ([d41cf60](https://github.com/yannelli/pi-rust/commit/d41cf60b78bf37846126b4bfbdfb0a65a7ad081e))

## [0.12.13] - 2026-11-11

### Fixed

- **ai:** keep metadata credentials off the proxy and stored credentials private ([3d03430](https://github.com/yannelli/pi-rust/commit/3d03430e99247cd742c68a9879d55e8e8006adf3))
- **coding-agent:** keep temp files of shares, prompts and command output private ([ac87b15](https://github.com/yannelli/pi-rust/commit/ac87b150c5ad4cc6b20b080a98982ccc82fe81e0))
- **chord:** refuse packed payloads in text frames from WebSocket clients ([d71d3b2](https://github.com/yannelli/pi-rust/commit/d71d3b21a15a99a20b70a58a3cbc82206ea82bee))
- **schema:** stop following a $ref cycle on the same value ([9e93856](https://github.com/yannelli/pi-rust/commit/9e938569bdc2f6945326b03de39e358ed25188a6))
- **tui:** keep image data from ending its terminal sequence ([fe636d3](https://github.com/yannelli/pi-rust/commit/fe636d36428a659818ce71d272d611ff9a019233))
- **js:** check the TLS peer before a client sends its queued writes ([3307eca](https://github.com/yannelli/pi-rust/commit/3307eca6f8a27bb5aabb9de028bedfaf40a29e47))
- **resources:** let a worktree inherit trust only when its repository lists it ([f8adbc6](https://github.com/yannelli/pi-rust/commit/f8adbc615b68ab5be42b0d74d66b6405953abbfd))
- **deps:** update rustls, webpki roots, tokio, zstd, pulldown-cmark and rustix to patched versions ([e83836b](https://github.com/yannelli/pi-rust/commit/e83836be42990efd6a8aff0dd179dad771bc9934))
- **ci:** release only CI runs of this repository, with least-privilege tokens ([1a324ff](https://github.com/yannelli/pi-rust/commit/1a324ff2bbb23aa786056b0e2cdcae1290991dca))

## [0.12.12] - 2026-11-11

### Added

- **extensions:** pick the account of a request with before_provider_auth ([7cb2d5d](https://github.com/yannelli/pi-rust/commit/7cb2d5d61695b37b6d09bb07e3d5e92af4d0b36a))

### Fixed

- **extensions:** find classifier and image models by type in ctx.modelRegistry ([2f0768e](https://github.com/yannelli/pi-rust/commit/2f0768e2b5446412cc18ec0078ec81aa7353b5fd))

## [0.12.11] - 2026-11-04

### Added

- **settings:** read project config from the main checkout in git worktrees ([17e522b](https://github.com/yannelli/pi-rust/commit/17e522b347350aae81550db9b4526832d250ae3e))

## [0.12.10] - 2026-11-04

### Added

- **extensions:** let extensions draw the expanded body of tool results ([9b364e3](https://github.com/yannelli/pi-rust/commit/9b364e349e95fb5c9532eed3ba62c64462e4d134))
- **extensions:** advertise the contextEntries feature to native extensions ([646258f](https://github.com/yannelli/pi-rust/commit/646258fd91cf1b513bd37d0c7f2c73a84adb941f))
- **tools:** let tool_search find deferred skills and agent configs ([a74b1bd](https://github.com/yannelli/pi-rust/commit/a74b1bdd81a0659cad744f2db50c07c934ee5d4a))
- **tui:** editor border color and prompt layouts for extensions ([00a9e40](https://github.com/yannelli/pi-rust/commit/00a9e40108604e8fc30c53a83ed97fc88cfe0db2))
- **tui:** truncate, wrap, or scroll list rows that do not fit ([d2c5ac6](https://github.com/yannelli/pi-rust/commit/d2c5ac6edd2fca4ea0654be5a08032732738c6c7))
- **model:** remember the last selected model as the default ([f373137](https://github.com/yannelli/pi-rust/commit/f3731374051ab7da190743e9f2bb4c9001f520aa))
- **interactive:** send a queued message now ([d3b4e46](https://github.com/yannelli/pi-rust/commit/d3b4e465c006e3ee6b9ca434e2a52b8d5f171f9e))
- **acp:** label the fast mode option Fast off and Fast on ([be9cee3](https://github.com/yannelli/pi-rust/commit/be9cee3462e9d10db7a659d83d90293cf4da7813))
- **mcp:** add a lazy lifecycle that connects servers on first use ([0680f4b](https://github.com/yannelli/pi-rust/commit/0680f4b5f570bac19104d672ccdc41a3afe14868))
- **acp:** add and edit custom ACP agents in /acp ([e4ce5ae](https://github.com/yannelli/pi-rust/commit/e4ce5ae25b3c6fb32d9bd89b968bd72ac26ea511))
- **acp,rpc:** run built-in commands without a model call ([e77c983](https://github.com/yannelli/pi-rust/commit/e77c9834b03a42d2e35086015609816d17d0d595))

### Fixed

- **session:** keep queued extension messages when the queue is cleared or a run ends ([aacebf9](https://github.com/yannelli/pi-rust/commit/aacebf90c28b1aa35529a8b38b6f1c884f652240))

## [0.12.9] - 2026-11-03

### Added

- distribute pi through a Homebrew tap ([b46818d](https://github.com/yannelli/pi-rust/commit/b46818d836b752771c022ba77c32af15b45a8794))

## [0.12.8] - 2026-11-03

### Fixed

- **interactive:** wait for the saved entry before message_display ([de90b37](https://github.com/yannelli/pi-rust/commit/de90b3778d2d7bf876241117b18df1cdc7d2cd3d))

## [0.12.7] - 2026-11-03

### Added

- **extensions:** add ctx.getContextBreakdown and split tool parts ([24ea4f1](https://github.com/yannelli/pi-rust/commit/24ea4f159c3426defaaaec18be4e56b94f575623))
- **interactive:** show /context use as a 10-cell braille bar ([0980534](https://github.com/yannelli/pi-rust/commit/098053418b09fae606342ed3085222fcaa332cc6))

## [0.12.6] - 2026-11-02

### Added

- **interactive:** draw the /context grid with braille cells ([209ea32](https://github.com/yannelli/pi-rust/commit/209ea3249687c03c30ce5734093f801eed379d03))

## [0.12.5] - 2026-11-02

### Added

- **interactive:** show /context usage as a dot grid ([eae35ee](https://github.com/yannelli/pi-rust/commit/eae35eed3c80a4d5a89ecb58cad621c16cae523d))

## [0.12.4] - 2026-11-02

### Added

- **extensions:** let extensions call MCP tools with mcp.callTool ([6a13fa2](https://github.com/yannelli/pi-rust/commit/6a13fa22d95ec36e304fd61c99d1457d1367ad18))

## [0.12.3] - 2026-11-02

### Added

- **extensions:** native UI hooks for tool rows, theme, working indicator, and chat style ([f6e97b6](https://github.com/yannelli/pi-rust/commit/f6e97b62508394d8d36044edc13b4c36b708345c))
- **extensions:** add instructions_loaded, prompt_expansion, notification, tool_call_blocked, and cwd_changed events ([de4c2ff](https://github.com/yannelli/pi-rust/commit/de4c2ff41d234b919f3a78dc0ac9a778d17fc60e))
- **mcp:** support elicitation requests with extension events ([b7d8ba6](https://github.com/yannelli/pi-rust/commit/b7d8ba65e2a4fab4dad844a79220e59fce93d00f))
- **extensions:** add the message_display event for display-only text ([beddeab](https://github.com/yannelli/pi-rust/commit/beddeab5ec506978e9c43d45ce7c04342461a596))

## [0.12.2] - 2026-11-02

### Added

- **durable:** continue conversations without a new input (upstream fb524dd2e) ([2fd3401](https://github.com/yannelli/pi-rust/commit/2fd3401926d13fcd92d2d906d7d1fdcd2c7f1453))

## [0.12.1] - 2026-11-02

### Added

- **durable:** run unoffered calls as tool tasks (upstream 1c6928b30) ([55e45a2](https://github.com/yannelli/pi-rust/commit/55e45a2f0189ce6449043e9e9fb97fff65139f54))
- **sdk:** support child session scoped models ([2dbcdad](https://github.com/yannelli/pi-rust/commit/2dbcdad281c84f59e1d4ed5b036e17af727e4d0d))
- **durable:** reject input on idle conversations (upstream 6a2825113) ([e9ba109](https://github.com/yannelli/pi-rust/commit/e9ba1098c53b8fd4b65e95cce6965cd9b9ed0450))
- **durable:** run after-tool hooks on all task results (upstream 87eff524f) ([1b2b93e](https://github.com/yannelli/pi-rust/commit/1b2b93e919f49d073cc7875e3dd3d400104c4989))
- **sdk:** bridge loader extensions into child sessions ([d8aebe9](https://github.com/yannelli/pi-rust/commit/d8aebe97f6710eba3e3d1580d3a9bf1b3f0faec2))
- **sdk:** expose child session controls and persistent events ([6787e30](https://github.com/yannelli/pi-rust/commit/6787e30c587f64b9fdf749752a407d43ee3b0b11))

### Fixed

- **session:** roll back failed session writes (upstream 807a5c051) ([622f0aa](https://github.com/yannelli/pi-rust/commit/622f0aa3f74b74f02a7e99bf0d017ea6ee4b3999))
- **cli:** report a deleted startup directory (upstream 88ffcdc73) ([c21caa3](https://github.com/yannelli/pi-rust/commit/c21caa3924ce4a058050b01efc36ad57d2c8e1ce))
- **sdk:** resolve summary auth through the session stream (upstream 6fed3cfb9) ([8108e1b](https://github.com/yannelli/pi-rust/commit/8108e1b13c484becb7b4c97fab8ce9b7de5f33bb))
- **mcp:** accept local login and logout (upstream be15fe3c1) ([f7659e8](https://github.com/yannelli/pi-rust/commit/f7659e820c00170249c430c313dd9c2b31a60ece))
- **mcp:** preserve concurrent direct-tool activation ([35ad820](https://github.com/yannelli/pi-rust/commit/35ad8203e28c63f3646d58d4eddf2f478fabc890))
- **ai:** retry Bedrock preferred strict tools (upstream 842c73170) ([13404a4](https://github.com/yannelli/pi-rust/commit/13404a4053c412e1b7fd7fc561e8f3552ac25211))
- **mcp:** preserve concurrent direct-tool activation ([da89292](https://github.com/yannelli/pi-rust/commit/da89292ea32bdae1a0e89d5440a56ea7325595cc))
- **sdk:** preserve child prompts and extension bus startup ([422ca68](https://github.com/yannelli/pi-rust/commit/422ca687b58313c0b058f1206736a84e7ef5bc90))
- **sdk:** bind loader providers to child model runtimes ([a2d8e59](https://github.com/yannelli/pi-rust/commit/a2d8e59e40d4bb81fe42bcceb2f6c8387adc7ba7))

## [0.12.0] - 2026-11-01

### Breaking Changes

- **acp:** identify executing MCP tools in permission requests ([0ae33ed](https://github.com/yannelli/pi-rust/commit/0ae33ed695862d413639be0b6ef448ec1fb899d7))

### Added

- **sdk:** expose ProjectTrustStore to extensions (#181) ([f0be171](https://github.com/yannelli/pi-rust/commit/f0be171fb3e2024add1f43c0a9319b7db6b3c8d2))
- **sdk:** isolate model runtime instances ([77c5d48](https://github.com/yannelli/pi-rust/commit/77c5d486c9fd11a25532a6a2541b9c523f14d3f3))
- **sdk:** retain native resource loader state ([9818141](https://github.com/yannelli/pi-rust/commit/9818141bfb20534b91a1d91aa1c2325a93b09d4b))
- **sdk:** implement SettingsManager storage and state contracts ([a6369ef](https://github.com/yannelli/pi-rust/commit/a6369ef895ccac1049c24291d530b8943a84e80a))
- **sdk:** implement SessionManager appendUsage ([cda3cd4](https://github.com/yannelli/pi-rust/commit/cda3cd4fd4c54a99bfaa2da86b622fb894ac39a4))

### Fixed

- **sdk:** preserve appendUsage payloads ([6fa8c77](https://github.com/yannelli/pi-rust/commit/6fa8c771c8bdf6430d7ac491611b8abd0fc25031))
- **settings:** match Windows paths and directory errors ([73dcf5e](https://github.com/yannelli/pi-rust/commit/73dcf5e3c83e0d68bfe1d154a4b1a68a60b8f693))
- **mcp:** close transports when setup is cancelled ([b959276](https://github.com/yannelli/pi-rust/commit/b9592760876eedd8d131998cfb364ad24eb764b9))
- **cli:** register termination signals before print work ([a05efbc](https://github.com/yannelli/pi-rust/commit/a05efbcfa1282466813413711f96c430f9666416))

## [0.11.2] - 2026-11-01

### Fixed

- **cli:** register termination signals before print work ([f9ced4b](https://github.com/yannelli/pi-rust/commit/f9ced4b8301c674183456c2acc73546d846028d3))

## [0.11.1] - 2026-11-01

### Fixed

- **mcp:** close transports when setup is cancelled ([5f12721](https://github.com/yannelli/pi-rust/commit/5f12721e3bab65d33bfcfa04c522a5336d9a287d))

## [0.11.0] - 2026-11-01

### Breaking Changes

- **acp:** accept client stdio MCP servers ([babda88](https://github.com/yannelli/pi-rust/commit/babda88015c340dec0ebc8e9cdc88dff72439ac1))

## [0.10.10] - 2026-11-01

### Fixed

- **js:** match Node realpath path-walk behavior ([c364d1c](https://github.com/yannelli/pi-rust/commit/c364d1c369a2f3f0b6efe027aaedcfaf8e5f91cb))

## [0.10.9] - 2026-11-01

### Fixed

- **js:** mark received IPC sockets close-on-exec ([a2a6e97](https://github.com/yannelli/pi-rust/commit/a2a6e97b15f0bb1be2adeb21a1fa330baf2a9ddf))

## [0.10.8] - 2026-11-01

### Fixed

- **js:** update Windows directory timestamps with Node precision (#177) ([89c67b8](https://github.com/yannelli/pi-rust/commit/89c67b84cf3160e61bbb64091e0242a29f2f3987))
- **tui,coding-agent:** handle selection page keys in all scrolling lists (upstream 3bae85274) (#178) ([b7abd73](https://github.com/yannelli/pi-rust/commit/b7abd730a483f2f153d74efac9c179bf3ab0bc0d))

## [0.10.7] - 2026-11-01

### Added

- **acp:** configure Antigravity sessions before prompts (#176) ([e6deb1e](https://github.com/yannelli/pi-rust/commit/e6deb1eba0445282b3b74abe9dae621c48327a81))

## [0.10.6] - 2026-11-01

### Fixed

- **acp:** discover models and apply session controls before prompts (#175) ([bccd575](https://github.com/yannelli/pi-rust/commit/bccd5756f80cd0637302bfd009d898c57a6a7e32))

## [0.10.5] - 2026-11-01

### Fixed

- **js:** recover IPC handle transfers and release failed copies (#169) ([f271ea5](https://github.com/yannelli/pi-rust/commit/f271ea55ac90cd460d5b008375daa6bd0f56a5c1))

## [0.10.4] - 2026-11-01

### Fixed

- **ai:** use global Kimi login and complete tool schema types (#173) ([8f441d3](https://github.com/yannelli/pi-rust/commit/8f441d30f2e2fc3050cbca3705bf275234142ad9))

## [0.10.3] - 2026-11-01

### Added

- **sdk:** export project context loading (#174) ([ccaa6e0](https://github.com/yannelli/pi-rust/commit/ccaa6e09f45e3527a0065f0d48cbb06684591c49))

## [0.10.2] - 2026-10-31

### Fixed

- **auth:** persist rotated OAuth tokens after caller cancellation (#171) ([097aa7a](https://github.com/yannelli/pi-rust/commit/097aa7ad681c70abe4fec27118366307fb42e52c))

## [0.10.1] - 2026-10-31

### Added

- **extensions:** support project resource trust checks ([94277bb](https://github.com/yannelli/pi-rust/commit/94277bbcb4bbec2f707f881ffa5534fb79278d02))

## [0.10.0] - 2026-10-31

### Breaking Changes

- **durable:** return SQLite statement row counts (upstream 8025c414d) ([43e0421](https://github.com/yannelli/pi-rust/commit/43e04216ef481a4c590da2e33d85ae357f20af94))
- **durable:** add recoverable watch calls and align session reports (upstream 5f312dac4) ([3ac2a9e](https://github.com/yannelli/pi-rust/commit/3ac2a9e31ea68e7b75bede982a53eff7bab1a07e))
- **durable:** end interrupted runs at the restart limit (upstream b3a29f111) ([c889811](https://github.com/yannelli/pi-rust/commit/c889811f023cf8b887235a7764311b58623aff82))

### Fixed

- **durable:** preserve ready shell output when pipe readers stop ([38afd67](https://github.com/yannelli/pi-rust/commit/38afd673d72637eda23057db356c4858c3d5e614))
- **durable:** strip whole ANSI escapes from tool output (upstream 50d9f823e) ([e4ccde7](https://github.com/yannelli/pi-rust/commit/e4ccde79eb2767d2ed9bc74cfc3dc9302e52f39b))

## [0.9.2] - 2026-10-31

### Fixed

- **js:** retain transferred sockets until the receiver acknowledges them ([36575a9](https://github.com/yannelli/pi-rust/commit/36575a9a50987b379a7acd96d5a8500e5d54dd7b))
- **tui:** wrap wide math and stop bare URLs at CJK punctuation ([e567dc6](https://github.com/yannelli/pi-rust/commit/e567dc6925f1bf2d4220d80ec13a9d008600fc3a))
- **coding-agent:** bound pi.exec output and finish after child exit (upstream c466a3595) ([65eed61](https://github.com/yannelli/pi-rust/commit/65eed6127ed0fc31067346d6167cbc80ae7ce652))

## [0.9.1] - 2026-10-31

### Added

- **extensions:** expose upstream compaction exports ([f8a44f9](https://github.com/yannelli/pi-rust/commit/f8a44f9fb10cd69eb578f171aa14f63b0eff7076))
- **extensions:** expose upstream faux providers and image APIs ([f5977de](https://github.com/yannelli/pi-rust/commit/f5977de44b77d723314f66f9e67091c42ac3cc44))

### Fixed

- **extensions:** refresh vendored Markdown rendering ([9f5d2b2](https://github.com/yannelli/pi-rust/commit/9f5d2b278478211c7a783b44b28556f6f992574e))

## [0.9.0] - 2026-10-31

### Breaking Changes

- **durable:** add windowed views and paged transcripts (upstream f3255de76) ([07c49ff](https://github.com/yannelli/pi-rust/commit/07c49ffd0903d437e2d9634219a408c2c4a17906))

### Added

- **extensions:** vendor the editor, footer, model and settings selectors, and tool execution components ([dc102ee](https://github.com/yannelli/pi-rust/commit/dc102ee78dc5440869e2c70d55d9edf3a30c0cfb))
- **extensions:** vendor the session, tree, and theme selectors and the login dialog ([a94760f](https://github.com/yannelli/pi-rust/commit/a94760f687d8302856355fb7ef083a3eb8604b0d))
- **ai:** usage for builtin-OAuth slots with model scope, credits, and retry-after ([8a11994](https://github.com/yannelli/pi-rust/commit/8a119946066d8f72838e5cb0c0f2b3396d4f4c44))
- **extensions:** vendor the standalone interactive components of pi-coding-agent ([0ec93f4](https://github.com/yannelli/pi-rust/commit/0ec93f41c5d8da8c4643618cb0c330577812579f))

### Fixed

- **tui:** cancel timers safely during callback and thread teardown ([51a0c47](https://github.com/yannelli/pi-rust/commit/51a0c47a635c5dbaea1bab9e317bf8580fc0d72c))
- **ai:** build fixes for usage errors and the slot test login lookup ([914e8b2](https://github.com/yannelli/pi-rust/commit/914e8b265670291d8d8d550b29adda03511ba748))
- **ai:** bound ISO and HTTP date fields before the date math ([bf2e7b3](https://github.com/yannelli/pi-rust/commit/bf2e7b38df5db41f964ece3970dd6e87dda8eeb8))
- **ai:** exact usage window seconds, bounded times, and no Antigravity slot alias ([5950991](https://github.com/yannelli/pi-rust/commit/59509912ae585261d152606629a6f4df76de13f9))
- **js:** keep the sign of zero and format infinities in Intl.NumberFormat as Node does ([1ad2632](https://github.com/yannelli/pi-rust/commit/1ad2632251ab6a35dec9156a4c39cfeba69b257a))
- **js:** check the receiver and keep length 0 for Number#toLocaleString ([d2b2874](https://github.com/yannelli/pi-rust/commit/d2b2874bc70e8ba35ea8b78cb24f832cc611d97d))
- **js:** format Number#toLocaleString through Intl.NumberFormat as Node does ([b9c8e22](https://github.com/yannelli/pi-rust/commit/b9c8e229a840436201383474c38eebb9b1ed8231))

## [0.8.9] - 2026-10-31

### Fixed

- **chord:** unlock ownership before inherited descriptors close ([bac8585](https://github.com/yannelli/pi-rust/commit/bac858568fe1a044775fb9f02552d5b151638c02))
- **chord:** retain kernel ownership while probing socket-file locks ([db4fd5e](https://github.com/yannelli/pi-rust/commit/db4fd5e3fc6b40d743feff1c72c58afd13f6bc31))

## [0.8.8] - 2026-10-31

### Added

- **extensions:** native renderers, prepareArguments, oauth builtin, settings.set, auth.login ([833a01f](https://github.com/yannelli/pi-rust/commit/833a01fb8648c1f58ce3b1136c480ff0b7dfa029))

### Fixed

- **extensions:** reserve acpRegistryUrl from settings.set ([614c0ae](https://github.com/yannelli/pi-rust/commit/614c0ae5f432b8e78a01cb6ddd28491cb6ac0dfc))

## [0.8.7] - 2026-10-31

### Added

- **pi-js:** CompressionStream and DecompressionStream on QuickJS ([bbe2814](https://github.com/yannelli/pi-rust/commit/bbe2814a21fb13f0136f4b1d1a3d2962ce368224))
- **js:** encrypted private keys and exportKeyingMaterial in node:tls ([47a9089](https://github.com/yannelli/pi-rust/commit/47a90896e719f0b175dc6f55d724448f25924864))
- **extensions:** add the missing pi-ai and pi-tui module exports ([d49671d](https://github.com/yannelli/pi-rust/commit/d49671db69a57d385f1075c30db8eda880c4a3ef))
- **acp:** complete the ACP client integration ([046a0c2](https://github.com/yannelli/pi-rust/commit/046a0c2ca2444ef79e5d9da7a5ce8f888bf199bc))

### Fixed

- **ai:** stop retrying Zhipu usage limits (upstream c719d5b08) ([bd7b48b](https://github.com/yannelli/pi-rust/commit/bd7b48b7db1df96deb9b925c37c748ac2162bbbc))
- **ai:** detect LiteLLM pre-call context overflow (upstream d3398f826) ([6982e1b](https://github.com/yannelli/pi-rust/commit/6982e1b9dddda54687fa7cd3e6a105293507dded))
- **acp:** percent-encode resource_link file URIs ([c686eac](https://github.com/yannelli/pi-rust/commit/c686eac1d66fa93a89fe73d216e30e6b8531cf4d))
- **acp:** send agents Windows paths without the verbatim prefix ([d14e4d2](https://github.com/yannelli/pi-rust/commit/d14e4d2373e428b60f7216aaddee24463fec2f1e))
- **js:** check each tls key passphrase as Node does ([b3b1444](https://github.com/yannelli/pi-rust/commit/b3b1444990afaf73309760f37716f20355907172))
- **extensions:** ask the caller's AuthContext for the Vertex AI credentials file ([e859722](https://github.com/yannelli/pi-rust/commit/e859722bfcc0fe4aad49116be609342c8b6bf558))
- **acp:** gate the process test helper on Unix ([efa7016](https://github.com/yannelli/pi-rust/commit/efa7016628420e82365fea3bbb2e0e44d638015b))
- **parity:** retain the model catalog manifest in uploaded data ([6676ecb](https://github.com/yannelli/pi-rust/commit/6676ecb208ffceaaa78a4f4903b6cb4064b6c788))
- **acp:** clear agent commands on an empty available_commands_update ([60b52b0](https://github.com/yannelli/pi-rust/commit/60b52b0478673ff36a18e8338541654ba9818b05))
- **acp:** saturate the bridge tools/list cursor ([9cdf1e1](https://github.com/yannelli/pi-rust/commit/9cdf1e1e18b09a9655502c0be217abbe864830eb))
- **acp:** proxy pi-held MCP logins and stop agent process groups ([0ee654c](https://github.com/yannelli/pi-rust/commit/0ee654c4ffbff9d010977ef3788932edcd9bbf26))

## [0.8.6] - 2026-10-31

### Fixed

- **coding-agent:** preserve active tool order (upstream b9e3eef6c) ([6a624ab](https://github.com/yannelli/pi-rust/commit/6a624ab0f587b38cb6065d2c13334ad1a1ed26f2))

## [0.8.5] - 2026-10-30

### Added

- **tui:** add the /acp browser for ACP agents ([985574b](https://github.com/yannelli/pi-rust/commit/985574b91dad9ba25c6f2b0da9d4ff7b439732e0))
- **coding-agent:** register ACP agents from acpAgents as providers ([b485b74](https://github.com/yannelli/pi-rust/commit/b485b74286bd195e9bbe0b7f8201b5f847492b5c))
- **ai:** report SuperGrok and Grok Build usage for the xai login ([71adaf1](https://github.com/yannelli/pi-rust/commit/71adaf1882dba20a07f267db4c85ba6fb9d74aee))
- **interactive:** cap extension widget height and add /widgets ([4827a77](https://github.com/yannelli/pi-rust/commit/4827a773b5e1c5705758075efce19f5fa06d50ac))
- **usage:** show subscription limits with /usage, pi usage, and usage.get ([6787804](https://github.com/yannelli/pi-rust/commit/678780480138c7787168ac1f740e32fedfcb30d5))
- **ai:** add the acp provider for external ACP agents ([16771da](https://github.com/yannelli/pi-rust/commit/16771da2c4ad8a56ef818c0614a76098fb8bb00f))

### Fixed

- **interactive:** render again when the terminal size for extensions changes ([e7c1ed9](https://github.com/yannelli/pi-rust/commit/e7c1ed98d17797e14c0d11fc5ec13c9a4bbc2a9b))
- **extensions:** send the terminal height to native extensions ([e4f02d5](https://github.com/yannelli/pi-rust/commit/e4f02d5cdfa39dc259057672584a89331c322e75))
- **interactive:** keep the selected extension select option visible in short terminals ([f1c9a1b](https://github.com/yannelli/pi-rust/commit/f1c9a1bd4e03b6dd5e18fdb14f7528ffffabc20b))
- **interactive:** bound runtime disposal when quitting ([87725fc](https://github.com/yannelli/pi-rust/commit/87725fc734638472c28f41040d50c8e62dc1eaf3))
- **tui:** list a single-extension package once in /extensions ([f03bd69](https://github.com/yannelli/pi-rust/commit/f03bd6924faf58ba4598709f1c08bdb835008728))
- **extensions:** retain stderr labels for canonical path aliases ([b2dc180](https://github.com/yannelli/pi-rust/commit/b2dc1806b3304c1d94afb9dc29a1ee1fc34cc958))
- **extensions:** match Windows paths in stderr attribution ([27f41b2](https://github.com/yannelli/pi-rust/commit/27f41b20671eed409236def24aa8973435904709))
- **extensions:** show JavaScript extension stderr as chat warnings in the TUI ([0e042e3](https://github.com/yannelli/pi-rust/commit/0e042e3ce5562551ad00d2366d74c02875174e9d))
- **extensions:** send the bind mode in the native initialize request ([0fe4d57](https://github.com/yannelli/pi-rust/commit/0fe4d57a608e7a895efb103e55d80fbc5a9bf143))
- **ai:** read Antigravity usage through the shared ACP connection ([330cc38](https://github.com/yannelli/pi-rust/commit/330cc3893745e170e2a92caff3d9240778dd0fd5))
- **usage:** open the Antigravity usage session in the working directory, as the login does ([784760e](https://github.com/yannelli/pi-rust/commit/784760e3f30ae6be492b7ba2d5b04ce27f74e9f4))
- **extensions:** show native extension log lines as notifications in the TUI ([68003ce](https://github.com/yannelli/pi-rust/commit/68003ce252463ff09acb2d6560d9e55195168921))
- **codemode:** summarize union and multi-line output types in tool descriptions (upstream f6ee9ce9c) ([a8d1aae](https://github.com/yannelli/pi-rust/commit/a8d1aae5f575997d75e7e101c943020352c73eb2))

## [0.8.4] - 2026-10-30

### Added

- add fast mode for Anthropic, Codex, and Cursor models ([19b61e0](https://github.com/yannelli/pi-rust/commit/19b61e0e0c5e5611e843bf18acd3680ca4e4e3b4))

## [0.8.3] - 2026-10-30

### Fixed

- **ai:** group Cursor models and read Antigravity models from the server ([d804b44](https://github.com/yannelli/pi-rust/commit/d804b44dd47ac4d9ed6b6d6727604f68acbc7e26))

## [0.8.2] - 2026-10-30

### Fixed

- **ai:** show the Antigravity sign-in link and accept a pasted redirect ([75570e3](https://github.com/yannelli/pi-rust/commit/75570e33093a0c3ff9294b696a3894820094bdf4))

## [0.8.1] - 2026-10-30

### Fixed

- **js:** load registered ESM through require on Windows ([e5d109c](https://github.com/yannelli/pi-rust/commit/e5d109cf6cc7e9fff613bf2bac90080be974a39b))

## [0.8.0] - 2026-10-30

### Breaking Changes

- move the status line and iTerm2 integration to marketplace extensions ([62af9ce](https://github.com/yannelli/pi-rust/commit/62af9ce2e394e830764e207b157eb7dad132b3fe))

### Added

- **extensions:** extend native protocol v1 for SDK 1.1 ([3ef0614](https://github.com/yannelli/pi-rust/commit/3ef0614f966bd69d10ae7d84f333a8a0bd70ff85))
- **extensions:** select the extension runtime (quickjs, node, auto) ([2a314d2](https://github.com/yannelli/pi-rust/commit/2a314d2f51f81616d492aff777808be6fb32bdd0))
- **extensions:** send isProjectTrusted in the native ctx snapshot ([75ccd5c](https://github.com/yannelli/pi-rust/commit/75ccd5c779696fdb8f67eb1db1a20fdf978c4c4c))
- **js:** run extensions on a node child process ([f309c1b](https://github.com/yannelli/pi-rust/commit/f309c1b372e420afaefb33ea5dcb7f6cc9019d01))
- **tui:** browse and manage extensions ([742430d](https://github.com/yannelli/pi-rust/commit/742430ddeb969785b18ee5621aabbe78e7ae245c))
- **extensions:** expose SDK runtime modules and report export gaps ([6ee6d18](https://github.com/yannelli/pi-rust/commit/6ee6d183c0ea1e71da578a4c29ee4d8638361022))
- **extensions:** load native extensions through a JavaScript bridge ([79f71bb](https://github.com/yannelli/pi-rust/commit/79f71bb5e288cf80797fd114cfea0e0975678227))
- **extensions:** resolve pi.native entries as native: extension paths ([61b2474](https://github.com/yannelli/pi-rust/commit/61b2474fbdebeb9867d244011f720b8f1983b03d))
- **packages:** install signed marketplace extensions ([3fe599b](https://github.com/yannelli/pi-rust/commit/3fe599b5b665f1379b8f9de3e300d8228bdeab3e))
- **js:** add a backend selector to JsRuntimeOptions ([485c136](https://github.com/yannelli/pi-rust/commit/485c136743c46850295cb5ffef1f077e9d4fc014))
- **extensions:** add writeTerminal and footer stats, run state, and branch change hooks ([607a438](https://github.com/yannelli/pi-rust/commit/607a438aeb8cd8c217dddd6da75521978d62d5db))
- **tui:** configure providers and retry settings ([4bb5eae](https://github.com/yannelli/pi-rust/commit/4bb5eaecec884d49d5905689846028f27cb1d27d))

### Fixed

- **js:** make the Node backend and marketplace tests pass on Windows ([f54c65c](https://github.com/yannelli/pi-rust/commit/f54c65c264502905a97cdd4d4057490769fd51e9))
- **js:** drop an import that only the unix bootstrap test uses ([f3f2005](https://github.com/yannelli/pi-rust/commit/f3f2005f59edf49183eb173b0a7f03f3368f209c))
- **extensions:** close review gaps in native protocol 1.1 ([86ff4d5](https://github.com/yannelli/pi-rust/commit/86ff4d51a527aa1686ddfa9e1238478d3a8cb214))
- **extensions:** keep the session busy while a sendMessage-triggered turn starts ([baa0bb3](https://github.com/yannelli/pi-rust/commit/baa0bb36b4afbb0f7142b4a7960aa6e0636dc198))
- **js:** skip strings, comments, and regexes when hiding require calls ([7465168](https://github.com/yannelli/pi-rust/commit/7465168b5814136563bccbbc951436a0f972a250))
- **js:** move the Node backend protocol to a loopback socket ([8e44a9a](https://github.com/yannelli/pi-rust/commit/8e44a9a9239581d2c35d4ac51e22ebeb92888bcf))
- **extensions:** honor native event patches, gate ctx waits, report writeTerminal ([d8c3a0a](https://github.com/yannelli/pi-rust/commit/d8c3a0a1361c8a3a7d5adc54044fb6fa799995d7))
- **packages:** keep a marketplace install while another settings scope lists it ([2887954](https://github.com/yannelli/pi-rust/commit/2887954f77168eaf9d3a7311a3831e04e5f82ea4))
- **packages:** lock marketplace installs across processes with a lock file ([8a3069b](https://github.com/yannelli/pi-rust/commit/8a3069b1eeed85356529d10842c1c2e4dbc23dc1))
- **tui:** show pinned, up-to-date and offline marketplace updates in /extensions ([6525e78](https://github.com/yannelli/pi-rust/commit/6525e78ddf9ac5e0d12712c3061c40839af36364))
- **packages:** compare marketplace tags as semver and report pinned and offline updates ([8c79db0](https://github.com/yannelli/pi-rust/commit/8c79db00006f2405f38b46331e56ce4315f219d6))
- **packages:** skip and report an invalid marketplace entry so other packages still load ([c775e1b](https://github.com/yannelli/pi-rust/commit/c775e1b9b640007582cfd3f77298ca19f87c4581))
- **tui:** add a no limit choice for the server retry delay and fix the timeout description ([6a09112](https://github.com/yannelli/pi-rust/commit/6a09112a124a209982bcb88b8ac523f980a6c6c3))
- **js:** load registered CommonJS sources on Node before 22.15 ([e276c0c](https://github.com/yannelli/pi-rust/commit/e276c0c1c22fcd1f7e4baf9b8f6d3d2153d06320))
- **extensions:** hold native host requests until the first ctx ([b397eae](https://github.com/yannelli/pi-rust/commit/b397eae61e79242e056acb7afc8da3e1ef3f6287))

## [0.7.8] - 2026-10-30

### Added

- **ai:** add Cursor, Grok Build, and Google Antigravity providers ([630f541](https://github.com/yannelli/pi-rust/commit/630f541e84c3df90a36cf19394931617db509bb5))

## [0.7.7] - 2026-10-29

### Added

- **extensions:** add explicit CLI management commands ([50ab381](https://github.com/yannelli/pi-rust/commit/50ab381b0d9e73aafdfd3871c06be880d13c02bd))
- **iterm2:** offer confirmed current-pane setup with it2 ([314e6b5](https://github.com/yannelli/pi-rust/commit/314e6b58bcd0e4c8ea9ac84f40e6bb2df3c902f2))
- **models:** support global provider exclusions ([2b596ff](https://github.com/yannelli/pi-rust/commit/2b596ff2b03c01ac9f26cdb35a7172c383df4d95))

### Fixed

- **ai:** use the bound ChatGPT OAuth callback port ([ebdbaed](https://github.com/yannelli/pi-rust/commit/ebdbaed17567cc582d92b71cfec4f8c5c80d2ea3))
- **statusline:** terminate command input and preserve output on failure ([91f7acf](https://github.com/yannelli/pi-rust/commit/91f7acfedb2a0a91316d0a2b0f5432f175ca23b2))
- **tui:** recall slash commands and clear drafts with Escape ([5eab54a](https://github.com/yannelli/pi-rust/commit/5eab54a5ba8393fb4db84cd7cfa32c88d0549527))
- **acp:** separate permission modes from thinking controls ([c616f1c](https://github.com/yannelli/pi-rust/commit/c616f1c23caac15775b3fa48dca23818f7a84649))

## [0.7.6] - 2026-10-29

### Added

- **tui:** add statusline editing and matching themes (#120) ([19bc346](https://github.com/yannelli/pi-rust/commit/19bc3461f027b2720f0475b90a5b48ea3887ba90))

## [0.7.5] - 2026-10-27

### Added

- **coding-agent:** add an optional iTerm2 integration and /terminal-setup ([a152176](https://github.com/yannelli/pi-rust/commit/a1521768b42d5d2bf097beb2ab77758954bc4ae1))
- **coding-agent:** add a customizable status line ([e36f66f](https://github.com/yannelli/pi-rust/commit/e36f66f44f182c9c55f68205ab62aac78ea4c026))

### Fixed

- **coding-agent:** draw the original pi logo in rust colors ([cc1ba11](https://github.com/yannelli/pi-rust/commit/cc1ba112157b3265dd11564879e97e347926480f))

## [0.7.4] - 2026-10-27

### Fixed

- **coding-agent:** draw the pi-rust gear logo in the TUI ([24a2fbe](https://github.com/yannelli/pi-rust/commit/24a2fbeb00e40d85bdf868982221ee62240426dc))

## [0.7.3] - 2026-10-27

### Fixed

- **release:** ship the licenses of code ported from Node.js and the MCP TypeScript SDK ([5afaf56](https://github.com/yannelli/pi-rust/commit/5afaf565b471dfcc895778fe73194549721193b1))

## [0.7.2] - 2026-10-27

### Fixed

- **release:** ship the licenses of third-party crates in the release archives ([28b9bc4](https://github.com/yannelli/pi-rust/commit/28b9bc40089fa4b358cb1fe6ec8a6d6517589646))

## [0.7.1] - 2026-10-27

Maintenance release.

## [0.7.0] - 2026-10-27

### Breaking Changes

- **durable,chord:** publish commits at adoption, address-following watches, synchronous observers (upstream 8b0caefc2) ([b4b9f18](https://github.com/yannelli/pi-rust/commit/b4b9f188ea1785ece86f57a0651f7c71e879e998))
- **ai,agent:** parse streamed tool-call arguments incrementally (upstream f715a15c1) ([cc04d32](https://github.com/yannelli/pi-rust/commit/cc04d329bcb0cd9147c6da604a4183c82baa6a46))
- **chord,durable:** Storage adopts inside the commit, watch types in Chord, explicit watch retirement (upstream 92ab53602) ([3dd52d4](https://github.com/yannelli/pi-rust/commit/3dd52d4cee8dfdb7105935cafca5af93694a4ff9))

### Added

- **durable:** partial commits append instead of assigning (upstream da412b039, durable part) ([6447346](https://github.com/yannelli/pi-rust/commit/6447346197cc795267dbdbeb919b8a2aa91bf631))
- **coding-agent:** let inline ctx.ui.custom() components report blocked program status (upstream c1810bf70) ([e8c378d](https://github.com/yannelli/pi-rust/commit/e8c378d42cf508d804059ec6839843e765c702e2))
- **durable:** deferred storage of throttled commits (upstream 6c2fd73b0) ([d117f73](https://github.com/yannelli/pi-rust/commit/d117f7302406cffedd3e092ff104e7effdfc7b83))
- **coding-agent:** show model names in model selectors when they add information (upstream 606af8662) ([19c8b2e](https://github.com/yannelli/pi-rust/commit/19c8b2e20d43d19440a50563d04b98f54ed4371c))
- **coding-agent:** confirm device-code browser and clipboard actions (upstream 7151099d0) ([edd0284](https://github.com/yannelli/pi-rust/commit/edd0284a41d344be33a33855e8d4e5975be3b23b))
- **coding-agent:** add messageId and timestamp to markdown transformer context (upstream 64627838b) ([284d8f6](https://github.com/yannelli/pi-rust/commit/284d8f647744bcedb589bc9c1d51417d346b4c25))
- **chord,durable:** PendingOps folds pending ops for slow consumers; Watch delivers one call per busy period (upstream d8d99950a) ([2a7c2a2](https://github.com/yannelli/pi-rust/commit/2a7c2a2ebfab4786f2aa644e50722508ff47ca06))
- **chord:** append_text records a string append without comparing the strings (chord part of da412b039) ([29aab97](https://github.com/yannelli/pi-rust/commit/29aab973ff1d297a1d0d57af4ca9a36dc3948ccf))
- **durable:** open a Harness read-only (upstream be14d9732) ([881a73b](https://github.com/yannelli/pi-rust/commit/881a73b46ddc5b6dbe45b8f4ccf12c4a10a9f79a))
- **ai:** regenerate models.json for Kimi K3.1 Pro and GPT-6.1 Terra (upstream 1de2d7ade, upstream 363ad78bf) ([cc91ffb](https://github.com/yannelli/pi-rust/commit/cc91ffb5b8ebf0be17ef18088b86865deb0ced62))
- **chord:** NativeWatchable, the in-process counterpart of Watchable (upstream 5e106ab1c) ([cbc6557](https://github.com/yannelli/pi-rust/commit/cbc6557b28b5a20a2ec21d8b2267153f7702384d))
- **chord:** shared watch-handle implementation (Watch, NativeWatch); Durable uses it (upstream 42cb822f1) ([2b310d0](https://github.com/yannelli/pi-rust/commit/2b310d0b7f6198e2a6c63bcf13b58bef8121e955))
- **ai:** image input for System One classifiers (upstream 7f225f25d) ([bc9f6f7](https://github.com/yannelli/pi-rust/commit/bc9f6f75ce2716582371589000cf6298d3aabe10))
- **ai:** add incremental StreamingJsonParser and ToolCallArgumentsStream (upstream f715a15c1) ([db269b2](https://github.com/yannelli/pi-rust/commit/db269b2147880ac8d5cde1f7a2e4660abf17bbac))
- **chord:** Watchable, the common interface of values that can be watched (upstream a2fd25f56) ([8b104a8](https://github.com/yannelli/pi-rust/commit/8b104a85adc625fdd78c1a6750a01a8e468403a9))
- **ai:** add totalFromProvider flag to usage cost (upstream 7c22a93d0) ([21a7780](https://github.com/yannelli/pi-rust/commit/21a7780cda83958c1a9683654e1e9db6d237349f))
- **ai:** carry responseModel on pi-messages terminal events (upstream 14c811841) ([bd8ec76](https://github.com/yannelli/pi-rust/commit/bd8ec761bd59636f59eff6236f4288b15baa9acc))

### Fixed

- **durable:** take a partial's changes when its commit is scheduled ([ba36d68](https://github.com/yannelli/pi-rust/commit/ba36d68b6287cf41f2b95ac91e1a9a84d3e36742))
- **coding-agent:** hidden thinking with an empty label renders no rows (upstream a6a7bac86) ([3be4239](https://github.com/yannelli/pi-rust/commit/3be42390087055f6a9ebb88e2fe08d7f7effb7e4))
- **coding-agent:** skip npm audit and fund output when installing pi packages (upstream 5fb9a0b11) ([1e17af4](https://github.com/yannelli/pi-rust/commit/1e17af4d8055c1d0a3e68b4cbfbf345566c4267f))
- **env:** watch a directory again once the backend dropped its watch (upstream issue 11342) ([05b4a5b](https://github.com/yannelli/pi-rust/commit/05b4a5b283c0a8136ae87a96e59490965896e88e))
- **tui:** recognize kitty F1-F12 sequences and ignore F13+ keys (upstream deb12d78e) ([2dd5179](https://github.com/yannelli/pi-rust/commit/2dd51796c18801cbc4950ceab5a548660bea41a1))
- **coding-agent:** default openai provider to gpt-6.1-sol (upstream f049787d9) ([2e7cda6](https://github.com/yannelli/pi-rust/commit/2e7cda6e19cd8b26683615a9a533df4e5de3b3f5))
- **coding-agent:** keep open extension dialog visible when the editor component is replaced (upstream 7853186d1) ([07caa50](https://github.com/yannelli/pi-rust/commit/07caa5093fa7b8707c53d083f689b66f8356febe))
- **coding-agent:** keep grep context lines aligned when a file has a lone CR (upstream fecc19e4e) ([7abe518](https://github.com/yannelli/pi-rust/commit/7abe51879fc3d09c2b507675defae3b39795ac5a))
- **durable:** record the requested thinking level on assistant messages (upstream d5b3de22d) ([f001178](https://github.com/yannelli/pi-rust/commit/f0011781a867f953148e1004bb0ab49c45618747))
- **durable:** continue runs after tool handoffs (upstream 38ff99177) ([40c3300](https://github.com/yannelli/pi-rust/commit/40c330092fe5862b8f874b44e467bdcf6261492a))
- **coding-agent:** cap pi.exec output and stop the command at the cap (upstream issue 11360) ([4cb1c6c](https://github.com/yannelli/pi-rust/commit/4cb1c6c1196a5d098a4c9dcf1fb80bda0915633b))
- **coding-agent:** refresh unpinned -e npm packages when a newer version exists (upstream issue 11375) ([e8171ff](https://github.com/yannelli/pi-rust/commit/e8171ffd09fc15331147bd505ca40b002300479f))
- **coding-agent:** wait for extension prompts before print mode exits (upstream issue 11238) ([998059c](https://github.com/yannelli/pi-rust/commit/998059ca78c2cceacaa5e79e704eba02dcf3a35a))
- **coding-agent:** strip CSI sequences with private parameter bytes (upstream issue 11377) ([9188c56](https://github.com/yannelli/pi-rust/commit/9188c5688a0bbd646ed5253f9afc4a0e20f50ebf))
- **coding-agent:** record the live thinking level after /tree navigation (upstream issue 11451) ([0443e6a](https://github.com/yannelli/pi-rust/commit/0443e6a7ca1e4a0b52deadcfeaca87ba3964cb58))
- **coding-agent:** pass the selected thinking level to tree branch summaries (upstream issue 11444) ([7a4d18f](https://github.com/yannelli/pi-rust/commit/7a4d18f2f131fb5420466c57e0396df1d6b3f4f4))
- **coding-agent:** name settings.json in the package install warning (upstream 6dfb54678) ([fb985d2](https://github.com/yannelli/pi-rust/commit/fb985d2fdb1e16c0b1daa01c0243445c6dd6dea8))
- **examples:** todo renderResult returns undefined on validation errors (upstream 3953e9ef4) ([1bb4686](https://github.com/yannelli/pi-rust/commit/1bb4686d23afa4cf97d41780e27db3e0d048e919))
- **coding-agent:** render streamed tool-call arguments once per frame, upstream f715a15c1 (tool rendering part) ([469de92](https://github.com/yannelli/pi-rust/commit/469de927d4d659f2a318c0c95af7e7bd3a1dd442))
- **coding-agent:** rank tools first when the search query is their name (upstream ae823bc0b) ([13e4735](https://github.com/yannelli/pi-rust/commit/13e47354efdcabdee5d1ae206afce04eeee4c870))
- **coding-agent:** resolve provider/id references when the provider id contains a slash (upstream 984cf6643) ([3ee9265](https://github.com/yannelli/pi-rust/commit/3ee9265ada12f7a4bb9631380716a8a8a9170d73))
- **coding-agent:** pass real path as npm prefix when agent dir is a symlink (upstream 5f960a0e2) ([7753279](https://github.com/yannelli/pi-rust/commit/77532792a86b6966a13f8b268b98bb40e44f03c0))
- **tui,coding-agent:** rank contiguous fuzzy matches and search session fields separately (upstream 8c03fef4d) ([5c1ef45](https://github.com/yannelli/pi-rust/commit/5c1ef455960eed2aa1465637681ce8cf5c342ed6))
- **coding-agent:** login dialog opens only web URLs, upstream 89c921d8b (login dialog part) ([82243d9](https://github.com/yannelli/pi-rust/commit/82243d9cfe6f67c98735af8cbaa47a3eb31412fd))
- **coding-agent:** decode pi.exec output across UTF-8 chunk boundaries (upstream 36be9c612) ([1281ecd](https://github.com/yannelli/pi-rust/commit/1281ecd793d32302d495af37aa26bf31fe0a84cb))
- **coding-agent:** render HTML export for sessions deeper than the call stack (upstream 1c720d285) ([97cb781](https://github.com/yannelli/pi-rust/commit/97cb781a7b89b94b0426b96f473b96d646e41b99))
- **coding-agent:** render system messages in HTML export (upstream 9359adf0c) ([6a48240](https://github.com/yannelli/pi-rust/commit/6a48240516e917425b1558727d76c453778ffce9))
- **coding-agent:** stop macOS shell groups before killing them (upstream 27cc6bfc0) ([6654a49](https://github.com/yannelli/pi-rust/commit/6654a4979b30699c6d5b5504cf4773b482f0e731))
- **ai:** apply modelOverrides to classifier and image models (upstream issue 11223) ([2a86741](https://github.com/yannelli/pi-rust/commit/2a86741aac7d0519abc963dbd4c8a580331881bb))
- **ai:** keep Bedrock strict tool sets within the union parameter limit (upstream issue 11416) ([c181a17](https://github.com/yannelli/pi-rust/commit/c181a17fb290b11c7d88a7245ee862a4329b315b))
- **ai:** do not send tool_removal for top-level Anthropic tools (upstream issue 11376) ([0de093e](https://github.com/yannelli/pi-rust/commit/0de093e95cbd8f3399f538a225c283e030595827))
- **ai:** harden OAuth URLs, pi-messages content indexes, and the CLI auth file (upstream 89c921d8b (ai part)) ([ce06cbd](https://github.com/yannelli/pi-rust/commit/ce06cbde8d54e15287230e93a92bedaad9544f80))
- **tui:** strip pasted escape sequences and end unfinished pastes (upstream issue 11383) ([cbbb8ae](https://github.com/yannelli/pi-rust/commit/cbbb8ae61c60eb35260b7a4212cac652f2848f62))
- **tui:** match F1 to F12 in Kitty forms and with modifiers (upstream issue 11345) ([6cc491f](https://github.com/yannelli/pi-rust/commit/6cc491fe15272adb4ba50c392a687fb5d09b2388))
- **mcp:** apply maxMessageBytes to HTTP JSON responses (upstream issue 11335) ([eaaa4dd](https://github.com/yannelli/pi-rust/commit/eaaa4dd4eb11268245951ab121171c9bb8d8e003))
- **codemode:** let scripts declare top-level tools and console (upstream issue 11226) ([555cb0f](https://github.com/yannelli/pi-rust/commit/555cb0f846b0639202902780041ec24f09c777e5))
- **ai:** use OpenRouter-reported total cost (upstream cae8d69e5) ([8cdbd99](https://github.com/yannelli/pi-rust/commit/8cdbd99f3c1f09ef3288fefd185b9fea4adb9ce9))
- **ai:** do not count faux cache writes as input tokens (upstream f3fa8bd92) ([44596ff](https://github.com/yannelli/pi-rust/commit/44596ffe0027404e0d9c589d467d5dc26c610458))
- **tui:** replace control characters in terminal titles (upstream 89c921d8b (tui part)) ([13a4c26](https://github.com/yannelli/pi-rust/commit/13a4c26eb8ed22632546f677d61fdff514f47650))
- **tui:** bound image line search by tallest registered image (upstream 1c8cb1781) ([8f87866](https://github.com/yannelli/pi-rust/commit/8f87866560852578251f38687f41aef317fa9efe))
- **tui:** crop boxed images scrolled above the fullscreen viewport (upstream 4464442f9) ([7f86cf2](https://github.com/yannelli/pi-rust/commit/7f86cf2298283c01a44ee6f44be7375cd7dd1961))
- **ai:** send fixed low top-level effort with Anthropic per-message effort (upstream e3bc05e87) ([95ee17b](https://github.com/yannelli/pi-rust/commit/95ee17b4c0ef415ebf26580ccfbd8853343c55da))
- **tui:** use iterm2 word characters for fullscreen double-click selection (upstream ff6896471) ([8aecadc](https://github.com/yannelli/pi-rust/commit/8aecadcd5bb8e8df742b9180073f4c6d04fc53ed))
- **tui:** stop nested blockquote rendering from growing exponentially (upstream 8a2ebd385) ([276e843](https://github.com/yannelli/pi-rust/commit/276e8439d8a5a5386e5ea1a40598ff33376c5f3f))
- **ai:** preserve literal data in Gemini tool schemas (upstream a7b94a03f) ([e6e8ed5](https://github.com/yannelli/pi-rust/commit/e6e8ed5f530e5fd7dbd32cc4fa6e2176d76a685b))
- **mcp:** accept only http and https OAuth URLs (upstream 9ffd27cfa) ([66e1b65](https://github.com/yannelli/pi-rust/commit/66e1b659a54dc887cd7121bcca89b378cd662566))
- **ai:** send const as enum in Gemini tool schemas (upstream 7314819f0) ([e7e3099](https://github.com/yannelli/pi-rust/commit/e7e3099ccd0ad8f2985cb2ea95d02fce5ddef2fa))

## [0.6.3] - 2026-10-27

### Added

- **coding-agent:** add the pi-rust logo ([7d2a345](https://github.com/yannelli/pi-rust/commit/7d2a34559b5a2c0efcec9a3a302c78d868d7c6f4))

## [0.6.2] - 2026-10-21

### Added

- **interactive:** add /retry to run the last prompt again ([a0f9484](https://github.com/yannelli/pi-rust/commit/a0f948483087058d6d83221768f37892dab1bc43))
- **interactive:** add /review for uncommitted changes ([87220e8](https://github.com/yannelli/pi-rust/commit/87220e84855d0d33f2fc2c8d9bb01f9231a24cd2))

## [0.6.1] - 2026-10-21

### Added

- **coding-agent:** add /context to show context window usage ([da84781](https://github.com/yannelli/pi-rust/commit/da84781e659f51720ab0431a81b874e787ca1828))
- **interactive:** add /undo for agent file changes ([ca18774](https://github.com/yannelli/pi-rust/commit/ca18774bb1b2cb6a17a0261ddc025fdac009d70a))
- **interactive:** add /diff to show uncommitted git changes ([2800be9](https://github.com/yannelli/pi-rust/commit/2800be9b075ec3f1ea23517e6bc541ee50aefa1c))
- **interactive:** add /init to write or improve AGENTS.md ([0bed88c](https://github.com/yannelli/pi-rust/commit/0bed88c990cb80573c34267b7cd0e8172f75e68c))
- **coding-agent:** --output-schema for print mode ([b62152a](https://github.com/yannelli/pi-rust/commit/b62152a5579a43b476a1c5e633f2f3abde013389))
- **ai,agent,coding-agent,durable:** move client identity and provider attribution into pi-ai (upstream adc5fa9f8, upstream 04a93bad8) ([f6198da](https://github.com/yannelli/pi-rust/commit/f6198da459e394ed52f18e5c59bfaf54e348f73e))
- **chord:** chord2 reload, code version retirement and clusters ([f4e9476](https://github.com/yannelli/pi-rust/commit/f4e9476202c91557a78a0e924864be1aa9a0ee3c))
- **chord:** chord2 connections, remote refs and WebSocket links ([c238924](https://github.com/yannelli/pi-rust/commit/c238924c9673c9a3943f196437872f1306a139f6))
- **coding-agent:** pi stats ([a6e9262](https://github.com/yannelli/pi-rust/commit/a6e926209df5ea1160fb289bab3723962c3abea6))
- **coding-agent:** --max-turns and --max-cost run limits ([a391aac](https://github.com/yannelli/pi-rust/commit/a391aacde24e70659aa3b2f479f099f12528e381))
- **coding-agent:** pi sessions list, rm and prune ([fd08285](https://github.com/yannelli/pi-rust/commit/fd08285033549cab549a4c32f4358aea643d5a3f))
- **coding-agent:** export sessions as Markdown ([7907fed](https://github.com/yannelli/pi-rust/commit/7907fed8d4a2046bdaa019e518e61b65beada558))
- **chord:** chord2 in-host runtime ([0f579c5](https://github.com/yannelli/pi-rust/commit/0f579c516316ff54f6de45a7637167e1480aaa07))
- **chord:** chord2 cells and objects ([afcf341](https://github.com/yannelli/pi-rust/commit/afcf3414ff4bbf4004ee7e80f812329652c49f07))
- **tui:** persistent prompt history with Ctrl+R search ([c2ac3e6](https://github.com/yannelli/pi-rust/commit/c2ac3e6b5e51649b89d4251dd229ac5b762626e2))
- **coding-agent:** pi doctor ([f12d809](https://github.com/yannelli/pi-rust/commit/f12d809816908c0f6fbd612ee9f77ccfb1d7f5c8))
- **coding-agent:** pi completion for bash, zsh, fish and PowerShell ([a0958ee](https://github.com/yannelli/pi-rust/commit/a0958ee928925a47870dccb2445d7cd982fdd765))
- **coding-agent:** notify when a long run finishes ([b4b0efe](https://github.com/yannelli/pi-rust/commit/b4b0efef528ed985e696382e27304f06c7bb6d41))
- install scripts for Linux, macOS and Windows ([7052bcd](https://github.com/yannelli/pi-rust/commit/7052bcdb66595712b028c8b91d54b269532d9615))
- **chord:** chord2 host manager and IPC links ([6add286](https://github.com/yannelli/pi-rust/commit/6add2863f116482f126a284c7ebdff613f365a3e))
- **chord:** chord2 wire frames, payload packing and memory links ([b2650b7](https://github.com/yannelli/pi-rust/commit/b2650b788a98069c23e3d37c07efc5f5b0793a3b))
- **chord:** chord2 errors, schema and contracts ([a5f8b5b](https://github.com/yannelli/pi-rust/commit/a5f8b5b61f5834747070a9184a60a97191361d9f))
- **schema:** pi-schema crate with the shared TypeBox-compatible validator, Value.Default and Value.Clean ([1e03274](https://github.com/yannelli/pi-rust/commit/1e03274d8ae2e8e2ce40692cccf0a60c42ff61c3))
- **durable:** SQLite TelemetryStore (upstream d9025a5f5, telemetry-sqlite half) ([fb13de1](https://github.com/yannelli/pi-rust/commit/fb13de1d44658951e90b3f917292a432a4ce4aaa))

### Fixed

- **ai:** sync the model catalog with upstream model data ([de80f34](https://github.com/yannelli/pi-rust/commit/de80f347589c975f8e4e66847cb4b3ae63777b13))
- **coding-agent:** skip a configured package that fails to install ([f9b4f07](https://github.com/yannelli/pi-rust/commit/f9b4f072e2c0c8c37120785f9414f1952ff30b8d))
- **ai:** lead with the first system message after session start context ([3ef1a65](https://github.com/yannelli/pi-rust/commit/3ef1a658f0ad4015427c745b9f557948aa6417bd))
- **coding-agent:** start a triggered extension message after compaction ([32cc54c](https://github.com/yannelli/pi-rust/commit/32cc54c89e83589da9a0bc500c906c9e5a02aa71))
- **durable:** give the built-in read tool a structured output schema ([130304f](https://github.com/yannelli/pi-rust/commit/130304f791e1b667b2f21c6c2210641a41feb8ac))
- **coding-agent:** rename the live session from the resume picker ([aa3cf0d](https://github.com/yannelli/pi-rust/commit/aa3cf0d43e8a9a0a843037976827e8d860ffaa6c))
- **tui:** keep the leading ~ when double-clicking a home path ([d01ca03](https://github.com/yannelli/pi-rust/commit/d01ca03ef830669d751bb238541aa5ae24ddf2b4))
- **tui:** rejoin a mouse report that the input timeout split ([98bb310](https://github.com/yannelli/pi-rust/commit/98bb310ca3d588203486c6f7bdf5ed8d10d3b7a7))
- **models:** refresh extension providers offline after a virtual model is removed ([69ba4fc](https://github.com/yannelli/pi-rust/commit/69ba4fc797c466bbf4eddcd1360038331e2581ca))
- **models:** refresh extension providers offline after registration ([da1a095](https://github.com/yannelli/pi-rust/commit/da1a0956a804747c0360ff37ff0029c4c3c42c6a))
- **codemode:** drop the bare open-object term next to typed allOf parts ([12f4d03](https://github.com/yannelli/pi-rust/commit/12f4d039189da20ddc19c8409a8735605ec9f8b3))
- **codemode:** keep deactivated direct tools hidden in only mode ([db0df5e](https://github.com/yannelli/pi-rust/commit/db0df5e23ba03bc607b593724691702a67438f8b))
- **codemode:** keep the sibling type of allOf constraints in declarations ([b4419e9](https://github.com/yannelli/pi-rust/commit/b4419e9c572686b2da8ce10785e3ba482d667ecf))
- **coding-agent:** report why pi.exec could not start a command ([2f6b4b2](https://github.com/yannelli/pi-rust/commit/2f6b4b2fb94ba33d2452375e548b29ac51941f02))
- **ai:** take subscription login context sizes from the OpenAI model list ([98c4720](https://github.com/yannelli/pi-rust/commit/98c4720c2eefff3edc5a4ddc193799ce6ccb19f8))
- **ai:** let uncached Codex retries fall back to SSE ([71a8760](https://github.com/yannelli/pi-rust/commit/71a876086b850e3de7dee2fc75252ed72d33e25e))
- **coding-agent:** omit tool results with the response in pre-prompt recovery ([3a3a378](https://github.com/yannelli/pi-rust/commit/3a3a37877deb344e2044b30d49f526511940f238))
- **ai:** hold Anthropic system updates past assistants with no blocks ([27fd19f](https://github.com/yannelli/pi-rust/commit/27fd19f33389e369d973e8b2358a20e34f71d002))
- **js:** port node:readline append-only input for TERM=dumb ([82a935a](https://github.com/yannelli/pi-rust/commit/82a935af3cbf75acdcbecddc39b83991f4a15a0f))
- **durable:** remove the exclusive SQLite operation and the replicated connection (upstream 4759f09fb, upstream 89e309581) ([eb5fac3](https://github.com/yannelli/pi-rust/commit/eb5fac30806a2c2dbf283e6bf199f090fd5734fa))
- **coding-agent:** activate extension tools registered after the branch recorded its loadout (upstream bd3c9b823) ([7c2c87d](https://github.com/yannelli/pi-rust/commit/7c2c87dc4653edaf8ff7c7cb9a9a7be88694c083))
- **coding-agent:** apply /compact instructions to the split-turn prefix summary (upstream adfc14461) ([d3a443e](https://github.com/yannelli/pi-rust/commit/d3a443ed402da8c8182d7480c9be96d096103d95))
- **tui:** escape regex metacharacters in single-segment fd queries (upstream 612a172e6) ([f15fb70](https://github.com/yannelli/pi-rust/commit/f15fb70b7c76c676b74d02692ead16535ce6668e))
- **ai:** retry relayed stream disconnects and match status codes as standalone numbers ([55a7fc8](https://github.com/yannelli/pi-rust/commit/55a7fc8accaed7423bf664542cacc7d1c7ea8d53))
- sync Cargo.lock with the v0.6.0 workspace version ([eb35852](https://github.com/yannelli/pi-rust/commit/eb358527684b120a2e0c09ddc93d4b1cec14f0f7))
- sync Cargo.lock with the v0.6.0 workspace version ([1cfa94e](https://github.com/yannelli/pi-rust/commit/1cfa94ee11df72205e5539af2268322b8db90227))
- **experimental:** complete a Session release when its worker retires ([bfb5f45](https://github.com/yannelli/pi-rust/commit/bfb5f45d5a195a2f37af7c18573bb5e0b6f59231))
- sync Cargo.lock with the v0.6.0 workspace version ([9de5692](https://github.com/yannelli/pi-rust/commit/9de5692e5d55a7bf702ce587ea92aa86fe5772c8))
- sync Cargo.lock with the v0.6.0 workspace version ([c49590f](https://github.com/yannelli/pi-rust/commit/c49590f90825c6755747866531a1e9a524e2c7e3))
- sync Cargo.lock with the v0.6.0 workspace version ([95ee714](https://github.com/yannelli/pi-rust/commit/95ee714397322df2070b2f9f755db1f9a86af563))
- **js:** drain a closing Unix socket like TCP ([c5aec1c](https://github.com/yannelli/pi-rust/commit/c5aec1cf7cdcb706bb3f2a2ceda80ff395c5edd6))
- sync Cargo.lock with the v0.6.0 workspace version ([b8e05af](https://github.com/yannelli/pi-rust/commit/b8e05af2d1ca4eb96cd8d9d30b14290bf95305ce))
- **js:** report an aborted socket read on Windows as ECONNRESET ([49336fa](https://github.com/yannelli/pi-rust/commit/49336faad2ef777a6d2dd4a99b68def43ff155ee))
- **js:** keep a closed HTTP/2 session's socket open until the peer ends it ([04623dc](https://github.com/yannelli/pi-rust/commit/04623dca65d88b1c0fd41484fa92fb40ec002e0e))
- **js:** keep an HTTP/2 session open after its own GOAWAY ([5dfacd8](https://github.com/yannelli/pi-rust/commit/5dfacd8232db377716532d353e65cfeb9d8405ea))
- **js:** let promise jobs run between HTTP/2 SETTINGS frames ([d9e18ca](https://github.com/yannelli/pi-rust/commit/d9e18ca0e38db87bad6abf0738344b90f007c157))
- **js:** emit tlsClientError before the TLS client sees the close ([6fffd9f](https://github.com/yannelli/pi-rust/commit/6fffd9f9fccb7c49d079ef537d086cd65f1dfce0))
- **coding-agent:** accept Windows Store shell aliases (upstream 28bea006b) ([df93a03](https://github.com/yannelli/pi-rust/commit/df93a031743e2e9dffc0e0a80e3ee8e8f867e412))

## [0.6.0] - 2026-10-21

### Breaking Changes

- **durable:** reject waits that close a wait cycle (upstream eb2fce43d) ([8a300b4](https://github.com/yannelli/pi-rust/commit/8a300b4d227875480efce797986f9440ee897c33))
- **durable:** deferred tools and the tool_search extension (upstream 77332f7a3) ([3b918c9](https://github.com/yannelli/pi-rust/commit/3b918c9ebae7387a03470804682232d242fdd138))
- **durable:** inputs placed as application entries, display-only writes appended at once (upstream e6b9a6af5) ([5177658](https://github.com/yannelli/pi-rust/commit/5177658b5c18998dbdca2460b15e730c25c05ed7))
- **durable:** one document per nested call; TaskRuntime::owned_tasks() (upstream 4ac0bd8c7) ([ad16fa4](https://github.com/yannelli/pi-rust/commit/ad16fa44054955c673b4354071eabbf653146cc4))
- **telemetry:** add TelemetryStore, trace renderer, and trace IDs (upstream d9025a5f5) ([8f9980c](https://github.com/yannelli/pi-rust/commit/8f9980c8570ef8d5a2decdd13908cc6af1203a56))
- **durable:** require checkpoint_when on document definitions (upstream 5c1736f82) ([a5d0ab4](https://github.com/yannelli/pi-rust/commit/a5d0ab42d7c475101f7e9c2585821fc3734046f6))

### Added

- **durable:** optional FileSystem::list_files for tree listings (upstream abfe62928) ([9d2a8f9](https://github.com/yannelli/pi-rust/commit/9d2a8f95febdea7832eda40461fe1513705ebeb0))
- **durable:** code mode listing, tool search, output, models.*, grammar; tool error rule (upstream 8bb180bec) ([0065bda](https://github.com/yannelli/pi-rust/commit/0065bda213773c23eb84a32c15fecd7635343bd9))
- **coding-agent:** add PI_CLIPBOARD_OSC52 to force OSC 52 copies (upstream 3e477eab5) ([6794362](https://github.com/yannelli/pi-rust/commit/679436236f089e5abd59e0ea4ca2c4fbc5c387e2))
- **coding-agent:** show elapsed and total time on codemode rows (upstream 014873d7d) ([63062b3](https://github.com/yannelli/pi-rust/commit/63062b3900ceb3b1aacb092fa39d75bdf8c73567))
- **durable:** bound the Session's document cache by use (documentRetentionMs) (upstream f44707e7f) ([d10b7af](https://github.com/yannelli/pi-rust/commit/d10b7affd73cce6ec4750321cb12bff9eab41fff))
- **durable:** code mode result lists the script's tool calls (upstream 127b77121) ([2eee4de](https://github.com/yannelli/pi-rust/commit/2eee4de5eb342711ebd90d404d43ded9a19aae51))
- **ai:** list the models of openai, xai, and google API keys (pi-rust extension) ([c02b11b](https://github.com/yannelli/pi-rust/commit/c02b11bbcf490e43812f59b5601945aef1c5240b))
- **durable:** durable code mode (upstream 7b597d148) ([76046ee](https://github.com/yannelli/pi-rust/commit/76046eeaac36f69d7cbbd626e77d5dc4fba2241c))
- **ai:** list the chat models of a github-copilot login (pi-rust extension) ([6b8f7c7](https://github.com/yannelli/pi-rust/commit/6b8f7c7eaa1a20bd2b7f8b400057308bf56957f2))
- **ai,coding-agent:** list the models of an Anthropic key or login (pi-rust extension) ([957acc8](https://github.com/yannelli/pi-rust/commit/957acc8cd9f19e34c8f439de5f0007c2b2839c87))
- **acp:** report turn token usage and session cost ([516ea20](https://github.com/yannelli/pi-rust/commit/516ea20981472f4685248a5b47512a7cea7c1250))
- **coding-agent:** wire reachesTools for JS extension tools and the tool listing (upstream 24382bedd) ([797a615](https://github.com/yannelli/pi-rust/commit/797a615bd89b3767a9e42ba4e50a4e30eaedd9ea))
- **ai:** list the models of the signed-in account for openai-codex ([67cb1cf](https://github.com/yannelli/pi-rust/commit/67cb1cf66acd794f9b69dd1aa98c1c90208b35f9))
- **ai,coding-agent:** list only the OpenRouter models a key may use (upstream ee409a85f) ([9e55318](https://github.com/yannelli/pi-rust/commit/9e55318bd17a643e9b5b5fde0f9dfc20c75ea43c))
- **pi-js:** add net listen reusePort on Linux and dgram source-specific multicast membership ([5ebec8e](https://github.com/yannelli/pi-rust/commit/5ebec8e43b8140f0bd9dca65d10042f866d63763))
- **pi-js:** send and read http2 custom settings, with SETTINGS ACKs driving localSettings and the settings() callback ([fae80c9](https://github.com/yannelli/pi-rust/commit/fae80c999da1b273ce763b5e63d68e6777c448bf))
- **pi-js:** add node:test snapshot assertions with Node's snapshot files and --test-update-snapshots ([2fca55c](https://github.com/yannelli/pi-rust/commit/2fca55c8b935d7370652b29efee16fdaf82bf29f))
- **env:** list_files for remote and local environments, node_platform (upstream b6fda579f) ([1261a26](https://github.com/yannelli/pi-rust/commit/1261a26fbcd8ec4d56c65d54ec9ed2098eed2de0))
- **pi-js:** step sqlite StatementSync.iterate() one row per next() on a cursor shared like Node's statement ([cfabfd6](https://github.com/yannelli/pi-rust/commit/cfabfd691e4ba84492ecec333032593a49e56878))
- **codemode:** show schema constraints in tool declarations (upstream 8a9c051f8) ([4ce2041](https://github.com/yannelli/pi-rust/commit/4ce2041f7bea7a7de25bea26fc0f89fd14062997))
- **codemode:** deterministic runs that the host answers (upstream 0fb1aee74) ([69d5c79](https://github.com/yannelli/pi-rust/commit/69d5c79b6e4cda13dd922a559f816c2dd89dc66c))
- **env:** add the listFiles operation to the daemon (upstream aa499c242) ([caf0a07](https://github.com/yannelli/pi-rust/commit/caf0a0798a1bd669084be2db88b5b5641c44df1d))
- **env:** report a terminal's foreground job with ptyForeground (upstream 74613de65) ([6df97fc](https://github.com/yannelli/pi-rust/commit/6df97fce0dbdb954caaa0cac493542b26c267120))
- **env:** add pty operations to the daemon (upstream 367b2bcf5) ([8c8d0f0](https://github.com/yannelli/pi-rust/commit/8c8d0f09efe429fadd54cc5a0751a83cfc51f0fb))
- **durable:** exclusive SQLite operations and a replicated connection wrapper (upstream 48c8f3228) ([0b4d001](https://github.com/yannelli/pi-rust/commit/0b4d001e07ce5979df86ff72a6e9079dbf1233b9))
- **pi-js:** support child_process stdio pipes above 2, file descriptors and fs streams, and TCP sockets as stdio entries ([b7d1d11](https://github.com/yannelli/pi-rust/commit/b7d1d11997aa48d85a94fb6c1fce671b099d50c5))
- **pi-js:** add readline terminal mode with line editing, history, and keypress parsing, used by the REPL ([af0afc0](https://github.com/yannelli/pi-rust/commit/af0afc0f26a9f7a63ca05c40a5d9d46a61fdd919))
- **pi-js:** parse multipart and urlencoded bodies in Body.formData and stream fetch request bodies ([cf624a6](https://github.com/yannelli/pi-rust/commit/cf624a661860d5f885c46ada4610595d058e2171))
- **pi-js:** add readable byte streams, BYOB readers, and Duplex.from for promises, functions, Blobs, and web streams ([0c246db](https://github.com/yannelli/pi-rust/commit/0c246dba6d1a632b7bd328db0c2d2c198bfcd806))
- **pi-js:** add fs fchmod, fchown, lutimes, statfs, lchmod, openAsBlob, and FileHandle chmod, chown, readableWebStream ([dad8ae0](https://github.com/yannelli/pi-rust/commit/dad8ae039dab9ede145a2cb7adcd215edb906a22))

### Fixed

- **js:** send the FIN before discarding unread bytes when a TCP socket closes ([3d5da00](https://github.com/yannelli/pi-rust/commit/3d5da000f48835fedc34721ba7ef45c898db8892))
- **ai,coding-agent:** drop models retired upstream (upstream e5fe9777b) ([4b29139](https://github.com/yannelli/pi-rust/commit/4b2913943d31aa53f08a1d3ca8ded7a254185444))
- **ai:** handle ChatGPT Business workspace usage limit errors (upstream cedefc532) ([f74748f](https://github.com/yannelli/pi-rust/commit/f74748f1085dadad42d260eaf051becac1c8e05f))
- **js:** start async host calls in the order JavaScript made them ([4f869f9](https://github.com/yannelli/pi-rust/commit/4f869f9ff8ea3518e4d3c1c67d301dc3af659669))
- **durable:** fail a run whose blocking compaction failed; keep compaction failures visible (upstream 89e5c2c07) ([648c61f](https://github.com/yannelli/pi-rust/commit/648c61f7f84efb58439f8ee877bd79a8f22a3ec9))
- **coding-agent,durable:** omit thinking from compaction summaries (upstream 15e7bdc14) ([ebce4de](https://github.com/yannelli/pi-rust/commit/ebce4de4bb0da06320c02f484a19307610aaabf2))
- **ai,coding-agent:** guard account model lists against redirects, unrelated lists, and upgrades ([73c3568](https://github.com/yannelli/pi-rust/commit/73c35687d7d70a7b958c9259bbdde1f028a26b68))
- **ai:** sync the model catalog with upstream model data (upstream fbc456d82) ([12509c0](https://github.com/yannelli/pi-rust/commit/12509c036127611b11f561dc81cb4d8858ef9b5d))
- **coding-agent:** restore terminal modes before process::exit in main and the config selector (upstream 9df819de3) ([eef6324](https://github.com/yannelli/pi-rust/commit/eef63249799a99ece3910f99a8360f5293013835))
- **durable:** detect the legacy WSL launcher from SystemRoot and fall back when it is empty (upstream 61060ddf8) ([ae3c129](https://github.com/yannelli/pi-rust/commit/ae3c12989c34bd72583f651ec68a23735e8be4c0))
- **coding-agent:** use tiered pricing and the model type check in the pi-ai compat helpers ([654a662](https://github.com/yannelli/pi-rust/commit/654a662714afadea7be900d82adaa20a98e371e3))
- **coding-agent:** warn and exit non-zero in print mode on truncated response (upstream 441f5767c) ([9d519e1](https://github.com/yannelli/pi-rust/commit/9d519e16939f959d9de096cad5d455332b8130cf))
- **coding-agent:** expand ~ in resource setting patterns (upstream 6a51a39d4) ([03516fb](https://github.com/yannelli/pi-rust/commit/03516fbda4ea52c5beea5470076507dd4d13f319))
- **coding-agent:** emit before_agent_start for runs started by custom messages (upstream a447ba11f) ([c00e605](https://github.com/yannelli/pi-rust/commit/c00e6057ed842fdd0c4a12b868eb6b091d07ed47))
- **coding-agent:** color the compaction indicator like the editor border when embedded (upstream dbc7ff87c) ([9c89aeb](https://github.com/yannelli/pi-rust/commit/9c89aebd656ab26702448ec35b3bd9c625cd8e24))
- **durable:** closing the code mode sandbox does not decide the script's outcome (upstream 04566631c) ([5f9574f](https://github.com/yannelli/pi-rust/commit/5f9574fcac3103ee64ad50b978135b6dd87ddf05))
- **js:** send a datagram at once when the OS takes it and report it on the next tick, so dgram send callbacks run before any reply as in Node ([6e377de](https://github.com/yannelli/pi-rust/commit/6e377de66ba912964df9827eb4b7128a7164c7af))
- **durable:** bound the scheduler's ownership indexes by live work (upstream ea448f454) ([2f2e3b7](https://github.com/yannelli/pi-rust/commit/2f2e3b7fe540a8ce75d64b7008eabba210d68d98))
- **js:** free a keep-alive client socket when the response ends after the request was fully handed to it, so a busy runtime still reuses it as Node does ([dc8a619](https://github.com/yannelli/pi-rust/commit/dc8a6199aaa5d1d1ce8cf9b659987715f7d47d58))
- **durable:** drop redundant nested-call parent check; test owned_tasks() with a held child (upstream e37cdc420) ([219bc54](https://github.com/yannelli/pi-rust/commit/219bc54c7b39bb54823fd37d2add4652a085640f))
- **codemode:** reject a misplaced @options line (upstream b6d505cd1) ([50bd9a8](https://github.com/yannelli/pi-rust/commit/50bd9a84b7017a0430348eaba7cb05ab9ef9194e))
- **mcp:** accept any JSON value as tool structuredContent (upstream 67996ab75) ([b7446ba](https://github.com/yannelli/pi-rust/commit/b7446ba4b11e1a5d0dd2ebb4f0558bbf5b03b31f))
- **parity:** harden the daily workflow and the report ([aa6932a](https://github.com/yannelli/pi-rust/commit/aa6932aa4408d7b7f86a3b5273db358e4d5cc106))
- **mcp:** stop listing MCP resources when connecting (upstream f4cca2dc2) ([8238187](https://github.com/yannelli/pi-rust/commit/8238187bfc8f3b8b108b368fcec60b331a85883e))
- **mcp:** describe pi mcp login --timeout as a limit on the whole sign-in (upstream 148622bc6) ([472aa31](https://github.com/yannelli/pi-rust/commit/472aa31abde3011120d6ff1a35b2cc6fbea58231))
- **coding-agent:** accept mcp.json files with a UTF-8 BOM (upstream bdd9f0399) ([aad7428](https://github.com/yannelli/pi-rust/commit/aad7428419ca5e672261e29dd955a089a1b69b04))
- **coding-agent:** expose @earendil-works/pi-ai/models in the extension loader (upstream 22dc6c26f) ([694dc43](https://github.com/yannelli/pi-rust/commit/694dc43964208659aa56fa6330fda1533a179a05))
- **coding-agent:** queue codemode scripts at the worker limit (upstream 885a564b3) ([299d8ff](https://github.com/yannelli/pi-rust/commit/299d8ffe3cf6bad8e6df22e92cd143ac73515276))
- **durable:** scheduler no longer visits every live task on each pass (upstream cb4375493) ([1418cce](https://github.com/yannelli/pi-rust/commit/1418cced3fcd0cb32d8808495d49687fb49f6750))
- **coding-agent:** keep clipboard helpers out of pi's process group so Ctrl+Z does not stop them (upstream f8ab362cc) ([d238187](https://github.com/yannelli/pi-rust/commit/d2381870811389d1d06047fcdbe95e228ba3b5bb))
- **coding-agent:** stack concurrent extension dialogs instead of replacing them (upstream 38847563f) ([10d464b](https://github.com/yannelli/pi-rust/commit/10d464b70ff389fc39c243e4ba17fb19741c6118))
- **codemode:** description says schema tools resolve with their value on failure (upstream 427052247) ([9acd33c](https://github.com/yannelli/pi-rust/commit/9acd33ce454897017e4f1b84e7cea91396d4730c))
- **mcp:** reject iss when no authorization server metadata was discovered (upstream c5f5b3282) ([750837d](https://github.com/yannelli/pi-rust/commit/750837d596172b22e47221c03e8360619a7a0b0c))
- **coding-agent:** render CJK emphasis in HTML export (upstream 26293e74f) ([9835aee](https://github.com/yannelli/pi-rust/commit/9835aee68001324eccef6bd735999d573b928a99))
- **coding-agent:** resolve Windows shells from installation directories (upstream 61060ddf8) ([76cfa90](https://github.com/yannelli/pi-rust/commit/76cfa90d533942cabfe43f098a3c949d03ba568b))

## [0.5.3] - 2026-10-21

### Added

- **tui:** enable Kitty images for Rex (upstream 396ecd7b8) ([18e9ae8](https://github.com/yannelli/pi-rust/commit/18e9ae8756c266cb89c0671449a1cb97e0d4fb77))
- **tui:** detect Rex terminal for OSC 8 hyperlinks (upstream 0ed1b0431) ([0012227](https://github.com/yannelli/pi-rust/commit/0012227a7583225b62293d4cf918926456840a62))

### Fixed

- **ai:** report malformed final tool call arguments for OpenAI APIs (upstream 87f9a3641) ([b857953](https://github.com/yannelli/pi-rust/commit/b857953935d31c1916a458916a20103fde6cf35c))
- **ai:** cap Windows delete-pending lock retries separately (upstream e6fb2581d) ([de3144a](https://github.com/yannelli/pi-rust/commit/de3144ae731509c326fe23337acbed50b53d39b6))
- **ai:** fall back on Anthropic strict tool limits (upstream d4d53612b) ([ac2ad28](https://github.com/yannelli/pi-rust/commit/ac2ad282ef285d38b81c1056574b8e967896a87c))
- **tui:** let unhandled wheel input scroll the transcript under a focused overlay (upstream 11f991145) ([de25ac8](https://github.com/yannelli/pi-rust/commit/de25ac839586293d77d00959da8b5b5ed9995fd1))
- **tui:** enable kitty images in herdr (upstream 78a3c10ba) ([27e4b23](https://github.com/yannelli/pi-rust/commit/27e4b234909cca818e3f84c92f50b6e1fdbd6546))
- **tui:** keep delayed terminal replies out of keyboard input (upstream edb2eb966) ([3902bef](https://github.com/yannelli/pi-rust/commit/3902bef441f6d100a49902fdf43fffc32202c33c))
- **tui:** restore terminal modes when the process exits without stop() (upstream 9df819de3) ([8b0589b](https://github.com/yannelli/pi-rust/commit/8b0589b54ad3f033588c51599692afe91364b3b5))
- **tui:** render CJK emphasis next to punctuation (upstream b2d0da6fe) ([4089fb3](https://github.com/yannelli/pi-rust/commit/4089fb3053aee12cb5ccd631dea16c840b9c0e2b))
- **tui:** stop unclosed display math from swallowing Markdown tables (upstream 2ed3118b0) ([0c95c81](https://github.com/yannelli/pi-rust/commit/0c95c81197adecf3ae03603b928ae819175bf80b))
- **ai:** drop Codex models the backend rejects for OAuth accounts (upstream fdce48eb4) ([7e98579](https://github.com/yannelli/pi-rust/commit/7e98579fac569f023f235e3ae901780754225304))
- **ai:** only list announced removals as still unavailable (upstream 530015d93) ([e7fd367](https://github.com/yannelli/pi-rust/commit/e7fd367bc6e691046cf19feb0f81537cb40bd84e))
- **ai:** keep the prompt cache across tool changes on Responses (upstream caa6967b6) ([9500d62](https://github.com/yannelli/pi-rust/commit/9500d626663514644468eb97afce77383b7d612e))
- **ai:** recover from Copilot request-size overflow (upstream 73f8de80b) ([460832c](https://github.com/yannelli/pi-rust/commit/460832c07287901ed3044597a753220884fb10ab))

## [0.5.2] - 2026-10-21

### Added

- **xtask:** add the parity report ([1688647](https://github.com/yannelli/pi-rust/commit/16886472405346d7e19f3e81e92f0752aa60b361))

### Fixed

- **xtask:** count node:-only modules on Node 22 and keep upstream model data ([9e8cff5](https://github.com/yannelli/pi-rust/commit/9e8cff5079424f5dc5e1cf09f81e9a0afee7595f))
- **xtask:** skip the model catalog when upstream model data is not generated ([bcbcde0](https://github.com/yannelli/pi-rust/commit/bcbcde02d9457f0a9e4e46c4ccb0ff768f3b23bb))

## [0.5.1] - 2026-10-21

### Fixed

- **coding-agent:** remove the Anthropic subscription extra-usage warning ([d50e0a7](https://github.com/yannelli/pi-rust/commit/d50e0a73381657798e0ea70773051cd681fb02c5))

## [0.5.0] - 2026-10-20

### Breaking Changes

- **ai:** add pi.ai.request and pi.ai.poll telemetry spans ([0f402d8](https://github.com/yannelli/pi-rust/commit/0f402d8d5c27c98773867d8f2757c467071857b8))

## [0.4.0] - 2026-10-20

### Breaking Changes

- **durable:** emit content-free harness telemetry ([13c5895](https://github.com/yannelli/pi-rust/commit/13c589596fec097b4d1320ee69fe1d8e28f0a3e8))
- **telemetry:** add propagation, span links, and metrics; Context::telemetry ([da0804d](https://github.com/yannelli/pi-rust/commit/da0804de82fa6ad25ca913d9926ccc7a5d7053fa))

## [0.3.0] - 2026-10-20

### Breaking Changes

- **durable:** crash-loop guard, typed reports, and inputs after failed runs ([7acb086](https://github.com/yannelli/pi-rust/commit/7acb086ae37810d9fd99263a1e30e2f5afe98392))
- **durable:** durable sleeping state replaces runtime.sleep ([cc7380b](https://github.com/yannelli/pi-rust/commit/cc7380b15ac811ff15617ab1367b79fc607c14fb))

## [0.2.4] - 2026-10-19

### Fixed

- **js:** deliver an HTTP/2 session's last frames before it reports closing ([9892f9b](https://github.com/yannelli/pi-rust/commit/9892f9b6277bbbee4364b9b425bdd8f4e0488bc9))

## [0.2.3] - 2026-10-19

### Fixed

- **interactive:** report ready only after the first extension bind ([dee9c05](https://github.com/yannelli/pi-rust/commit/dee9c0530f9b91cb74f055aca2cf63427106dfaa))

## [0.2.2] - 2026-10-19

### Added

- **js:** report os.cpus times from /proc/stat, host_processor_info, and NtQuerySystemInformation ([c11336c](https://github.com/yannelli/pi-rust/commit/c11336c410d5be8430759f24542b9ec80377d843))
- **js:** share SharedArrayBuffer memory between workers and let Atomics.wait block ([dd1c022](https://github.com/yannelli/pi-rust/commit/dd1c022ee31e9416bc7fe6be0cc4c37e70993f7b))
- **js:** add HTTP/2 server push and read the peer's SETTINGS frames ([47a07ca](https://github.com/yannelli/pi-rust/commit/47a07ca64505d1965f31fc61fc82d62e54316dec))
- **js:** add TLS over existing sockets and streams, SNICallback and addContext, and client session resumption ([161b0e3](https://github.com/yannelli/pi-rust/commit/161b0e3fe6614b6fe519bc259fce28f734aa1a8f))
- **js:** connect to looked-up addresses with Node 22's autoSelectFamily rules and events ([2fedbed](https://github.com/yannelli/pi-rust/commit/2fedbed807dd3677482dce9a04f3d5591f76d6c8))
- **js:** pass the real stdio descriptors to children with stdio 'inherit' when no output sink is set ([25764c5](https://github.com/yannelli/pi-rust/commit/25764c53b2f8f4858886e5c1a3ccdd814756d9dd))
- **js:** decode gzip, deflate, and brotli fetch bodies and send accept-encoding like undici ([63d253e](https://github.com/yannelli/pi-rust/commit/63d253e0c9e095164a454fe0fc553f92a03b5781))
- **js:** add node:wasi and the WebAssembly global on the wasmi interpreter, with resumable calls into JavaScript imports and shared memory buffers ([e332e3a](https://github.com/yannelli/pi-rust/commit/e332e3a571d6e709bd21d3b85441ebe630d51941))
- **js:** add node:inspector and node:inspector/promises with in-process Runtime, HeapProfiler, and Schema sessions ([2999a61](https://github.com/yannelli/pi-rust/commit/2999a617d64fb36b8e16835171be48161feb3982))
- **js:** add node:repl with vm contexts, multi-line input, dot commands, custom eval and writer, and top-level await ([bba6b5d](https://github.com/yannelli/pi-rust/commit/bba6b5d0e9960e621e6eb69dd31ba2406107b356))
- **js:** add node:test and node:test/reporters with suites, hooks, mocks, mock timers, run(), and TAP, spec, dot, and junit output ([879e38e](https://github.com/yannelli/pi-rust/commit/879e38ee12f7fd2a6b8754920a82b4dadc08de34))
- **js:** add node:sqlite with DatabaseSync, StatementSync, user functions, aggregates, and backup on the bundled SQLite ([9cbb6e8](https://github.com/yannelli/pi-rust/commit/9cbb6e83a84d3b3be09d5a6ee5ba7cddffc38844))

### Fixed

- **js:** keep an HTTP/2 session's socket writable after the peer half-closes ([bc13f0c](https://github.com/yannelli/pi-rust/commit/bc13f0ce6a9520aa9feba34f7faf7716521aa014))
- **js:** report a missing .load file argument like Node ([842a13f](https://github.com/yannelli/pi-rust/commit/842a13f716491498aa496d7d7c8b6831a9cd0bce))
- **js:** refuse to transfer WebAssembly.Memory buffers ([31a9705](https://github.com/yannelli/pi-rust/commit/31a9705a010821dd9947b53660001f9384d579ee))
- **js:** emit 'end' on sockets nothing reads and ignore shutdown failures like Node ([d773bde](https://github.com/yannelli/pi-rust/commit/d773bde3a12767ba3d2ce44dbe91b49ed60751ab))
- **js:** discard unread bytes before closing a TCP socket ([272a122](https://github.com/yannelli/pi-rust/commit/272a12200a55d791dcf75b121e106f7e676f69f7))

## [0.2.1] - 2026-10-19

### Fixed

- **experimental:** flush plugin package profile writes ([f5f9e13](https://github.com/yannelli/pi-rust/commit/f5f9e13a9ed6e6205992602ca3646d54e5d5b59c))

## [0.2.0] - 2026-10-19

### Breaking Changes

- **durable:** support namespaced SQLite storage ([a23c349](https://github.com/yannelli/pi-rust/commit/a23c349ff22f3ffacbc62763457077eb5f818b71))
- **ai:** remove the unused assistant-message frame API ([1df04eb](https://github.com/yannelli/pi-rust/commit/1df04ebeab79b11c5a9184c686ef17b481d4071e))

### Added

- **durable:** per-model compaction settings via compaction model overrides ([f427319](https://github.com/yannelli/pi-rust/commit/f42731908ef86238a805fa2606380d3cfb5fed7f))
- **coding-agent:** configure the session share destination ([fc93f71](https://github.com/yannelli/pi-rust/commit/fc93f711bf3a856a870594ff4e6152bc7d2c06e7))
- **ai:** refresh the model catalog from upstream pi ([f34e4f3](https://github.com/yannelli/pi-rust/commit/f34e4f36c65578f86ddf1ffeb3ad363fc33a7f20))
- **ai:** keep the prompt cache when changing thinking level on OpenAI GPT-6 ([404bd78](https://github.com/yannelli/pi-rust/commit/404bd7862eeed64224d37d00b3dbdda44a2d634a))

### Fixed

- **durable:** lead with the system baseline after a compaction that keeps assistant messages ([c8b3381](https://github.com/yannelli/pi-rust/commit/c8b33819990fd0951d024c3b7f22bb8cf90561d2))
- **coding-agent:** resolve model references through one provider selection policy ([e4bd988](https://github.com/yannelli/pi-rust/commit/e4bd988044854c32116ea8c9ede630cdb064340c))
- **coding-agent:** describe models.json fields and use pi.dev schema URLs ([fd3aabf](https://github.com/yannelli/pi-rust/commit/fd3aabf0ede47c7ff863c50fdcb6d6b6e0e9d440))
- **codemode:** bound live codemode workers across calls and sessions ([e247d66](https://github.com/yannelli/pi-rust/commit/e247d66bf147eddafd980f8259d224faf796d35b))
- **coding-agent:** restore active tools on session resume ([d6103de](https://github.com/yannelli/pi-rust/commit/d6103de78b421d6c90f69236cf8535da354212db))
- **coding-agent:** normalize read line-range labels ([052708f](https://github.com/yannelli/pi-rust/commit/052708f779162557e764708ecb957f9aa18c4ef0))
- **coding-agent:** keep empty quoted prompt template arguments ([da7f364](https://github.com/yannelli/pi-rust/commit/da7f36479be8cbd1adf17e132777996a2b74b895))
- **coding-agent:** remove fixed output limits from summary requests ([f6f96de](https://github.com/yannelli/pi-rust/commit/f6f96deb5a0c61368da332a05abadf75bb12f592))
- **ai:** port provider fixes from upstream pi 1.3.0 ([f8df167](https://github.com/yannelli/pi-rust/commit/f8df167f2c388dfd127b76752e2d21e627597dda))
- **ai:** report malformed finished tool-call arguments and keep invalid \u escapes ([19d0270](https://github.com/yannelli/pi-rust/commit/19d02707ed0ed480834a0420b8bd205cabf7276f))
- **ai:** retry more transient gateway and fetch errors ([a7d6676](https://github.com/yannelli/pi-rust/commit/a7d6676529f5fc101ad89b357d83a337e0932bfb))

## [0.1.11] - 2026-10-14

### Added

- **js:** add node:cluster with round-robin and shared servers, and pass TCP sockets and servers over IPC ([b45f092](https://github.com/yannelli/pi-rust/commit/b45f09262e6bece10e53393614a7443c69af2b04))
- **js:** add node:worker_threads with workers on their own runtime threads, cross-thread message ports, and BroadcastChannel ([1c3800f](https://github.com/yannelli/pi-rust/commit/1c3800fadd0ebd0b76f739b83007a048c0795c35))
- **js:** add node:vm with separate QuickJS contexts, interrupt-based timeouts, and compileFunction ([c059cd0](https://github.com/yannelli/pi-rust/commit/c059cd075421225387682d87b85eb1652c850df8))
- **js:** add node:http2 sessions, streams, and the compat API on the h2 crate over net and tls sockets ([81a854a](https://github.com/yannelli/pi-rust/commit/81a854a6802725749d139bc224c9746ccfe7cb26))
- **js:** add node:http and node:https in JavaScript over net and tls sockets, with an httparse head parser ([8d7a7be](https://github.com/yannelli/pi-rust/commit/8d7a7be4c798bdb7b9adfca159d637ca9ba181f7))
- **js:** add node:tls on rustls with ALPN, SNI, custom CAs, and Node's hostname checks ([22f8808](https://github.com/yannelli/pi-rust/commit/22f88086f72167990774ab68cd9bf10234f841dc))
- **js:** add node:dgram UDP sockets, with dgram and dns tests on localhost ([6f55b26](https://github.com/yannelli/pi-rust/commit/6f55b267555819efb305acb181cef76558ece3f2))
- **js:** add node:dns and dns/promises with system lookup and hickory-resolver queries ([2f53c9d](https://github.com/yannelli/pi-rust/commit/2f53c9dcff6dedb2bb786cc2230e5d34d9d891f0))
- **js:** add node:net sockets and servers over TCP, Unix sockets, and named pipes ([38c142d](https://github.com/yannelli/pi-rust/commit/38c142dc88f5e0e9ef102d38f8c1ffdd22e6c9ba))
- **js:** move the typed array byte copy into convert, keeping zlib.rs under 480 lines ([6875294](https://github.com/yannelli/pi-rust/commit/6875294f1e2a935868af05c0e805342357700c84))
- **js:** list zlib, async_hooks, and v8 in the README's Node support line ([d7be223](https://github.com/yannelli/pi-rust/commit/d7be2237817a35f8b2854aae38dee0dd4d2a22cb))
- **js:** add node:v8 with V8 wire-format serialize and deserialize, and heap statistics from QuickJS ([b8f6abd](https://github.com/yannelli/pi-rust/commit/b8f6abde399d11483c6cded5aad7973490c3af19))
- **js:** add zlib (deflate, gzip, brotli, zstd, crc32), async_hooks with async context, domain, punycode, sea, and trace_events ([851c4dd](https://github.com/yannelli/pi-rust/commit/851c4dd4ee6487f3afdedd4b5240e5588d6ba279))

### Fixed

- **js:** check the platform when IPC messages flow, since a forked child loads internal/ipc before process is built ([2564b08](https://github.com/yannelli/pi-rust/commit/2564b08149ee5a0f8cf2b089f274449c84f4877d))
- **js:** close listeners at once, defer reads on accepted sockets, ack passed handles, and end Windows pipes like libuv ([8a315e3](https://github.com/yannelli/pi-rust/commit/8a315e36f475a866237a6e7024b6dec0b730464f))

## [0.1.10] - 2026-10-14

### Added

- **js:** move node:crypto onto RustCrypto crates and add AES modes, DES, DSA, Ed448, X448, encrypted keys, and util.MIMEType ([9d30a36](https://github.com/yannelli/pi-rust/commit/9d30a36ea8ed776e000afd781c310bdf734320f1))
- **js:** implement child_process.fork with IPC, process.stdin and setRawMode, tty.ReadStream, native fs.watch, os priorities and interfaces, cpuUsage, resourceUsage, and abort ([19cc389](https://github.com/yannelli/pi-rust/commit/19cc38992e7cba9b50525e295bddc7803e34c54f))
- **js:** implement parseArgs, system error names, matchesGlob, fs.glob, cp filters, bigint Stats, perf_hooks timing, tracing channels, stream.compose, transcode, blob URLs, CallTracker, and module hooks ([e34eea8](https://github.com/yannelli/pi-rust/commit/e34eea8067ea40dd41acf9436217993d9d2717e2))
- **js:** implement node:crypto keys, signatures, AEAD ciphers, DH, ECDH, scrypt, hkdf, and primes ([2036fb1](https://github.com/yannelli/pi-rust/commit/2036fb1883bbf4905e551fa549833d0ba708a071))

### Fixed

- **js:** hold IPC messages until a message listener exists, and re-arm intervals from when they run ([4a20c2f](https://github.com/yannelli/pi-rust/commit/4a20c2f8afbdb0ae8dc263af62f35168e24984ae))
- **js:** report a macOS file write as change in fs.watch, and time out a stuck fork test with its step ([ef06722](https://github.com/yannelli/pi-rust/commit/ef067225667bc5df6ad2332280193d343fe93cae))

## [0.1.9] - 2026-10-14

### Added

- **evals:** gate Unix-only container paths for Windows builds ([95c2975](https://github.com/yannelli/pi-rust/commit/95c29751371e3cba652e0c14edc39744fbe3625d))
- **evals:** add the docs comparison CLI, container entrypoint, and Docker image ([31c31a1](https://github.com/yannelli/pi-rust/commit/31c31a1cf6de02b792820155159df96d30b44698))
- **evals:** add the pi harness, eval framework, suites, and fixtures ([18ecaf7](https://github.com/yannelli/pi-rust/commit/18ecaf71ba6c81fc3cabaea06d9df5ef810b2e3a))
- **evals:** add pi-evals crate with plan and report logic ([00df278](https://github.com/yannelli/pi-rust/commit/00df27819610e2aedb8a1ac56cc51e98b23a9a7c))

## [0.1.8] - 2026-10-14

### Added

- **experimental:** get the client TUI's server service handles before it waits for readiness ([f78f0ce](https://github.com/yannelli/pi-rust/commit/f78f0ce848e5c930f02ba2df75d1c0074729abf1))
- **experimental:** port the client, client runtime, client TUI, and the pi experimental command ([4592143](https://github.com/yannelli/pi-rust/commit/4592143f25ad9272373c5d967f82033802bfdb28))
- **experimental:** port the durable TUI shared by durable/ and vacation/ ([7e9dc2a](https://github.com/yannelli/pi-rust/commit/7e9dc2a25fd8327bea889f2368de3463a7af6416))
- **experimental:** port the Radius relay host, client transport, reconnect, and auth resolver ([5307c4c](https://github.com/yannelli/pi-rust/commit/5307c4ce0507fb70387837c95f6ad7f43ae43c91))
- **experimental:** port durable/, vacation/, and the coding agent Session worker Harness ([db07608](https://github.com/yannelli/pi-rust/commit/db07608b813f58816862d6b5a6798a36f185cecb))
- **experimental:** port the experimental server, coordinator, Session workers, plugins, and services ([37cd35d](https://github.com/yannelli/pi-rust/commit/37cd35d1b595d692d4fa3e02b054d791a81ee6e2))

## [0.1.7] - 2026-10-14

### Added

- **env:** port the pi-env client as crate pi-env with the conformance suite ([d9fb005](https://github.com/yannelli/pi-rust/commit/d9fb0053029673088b2d28092388c54ac10c2567))
- **env:** add the pi-env daemon as crate pi-env-daemon ([cef637d](https://github.com/yannelli/pi-rust/commit/cef637d49e2cbac73fca191a5925c20709614cf8))
- **durable:** port watchEvents and the harness-events tests ([b519ada](https://github.com/yannelli/pi-rust/commit/b519adacb197bfb7ad72cb31c3110a1c138cf877))
- **durable:** port the task graph view and harness-task-graph tests ([0393841](https://github.com/yannelli/pi-rust/commit/03938414a537a2f484fa234e91eaf6f8d8f336d2))
- **durable:** port coding tools read, write, edit, bash, and powershell ([2d4ac92](https://github.com/yannelli/pi-rust/commit/2d4ac929e4e6ab5067ce0d4e6445a4abe76516a5))
- **durable:** add Harness, Conversation handles, and conversation views ([81e1086](https://github.com/yannelli/pi-rust/commit/81e1086207e9395552f466931d191d16437c1f26))
- **durable:** wire the harness module and built-in entry kinds ([ae0dcef](https://github.com/yannelli/pi-rust/commit/ae0dcef2fea0a98c599c5f128c9a1bd5d26d2a52))
- **durable:** add harness scheduler runtime, generation, tool, compaction, and submissions (not yet wired) ([2260159](https://github.com/yannelli/pi-rust/commit/2260159eb99188895938d3078adff62abb37b894))
- **durable:** add harness data types, documents, context, prompt, and scheduler core (not yet wired) ([f3e736d](https://github.com/yannelli/pi-rust/commit/f3e736d2308a96f3515e9f9a4bedfc2787c0ba71))

### Fixed

- **durable:** report a file above a recursive mkdir as not_directory, and list every seed's first difference ([9abf062](https://github.com/yannelli/pi-rust/commit/9abf0623c0952104830847bdc480aca5dd140e0a))
- **durable:** refuse moving a directory into itself on Windows, and accept a late-join output that ends with the tool ([511cce0](https://github.com/yannelli/pi-rust/commit/511cce0bec2469025f7f7e4487858f3b6bc7a768))
- **durable:** refuse directory renames onto existing paths on Windows, as MoveFileExW does ([57da3b0](https://github.com/yannelli/pi-rust/commit/57da3b0833e908d7fdfad8b2f2f92521b8b7a9e2))
- **durable:** let an empty append to a directory succeed on Windows, as libuv does ([9008dec](https://github.com/yannelli/pi-rust/commit/9008dece83d6e8787244158591b3e391e095bab5))
- **durable:** map Windows errors through libuv's table, and refuse directory reads as Node does ([466ea88](https://github.com/yannelli/pi-rust/commit/466ea88dd407a7f1295e3dcaa1e495eba689e65b))
- **durable:** report writes and truncation of a directory on Windows as Node does ([6674980](https://github.com/yannelli/pi-rust/commit/6674980234089b6c7f49a783576a839a5f0b59cd))
- **durable:** match Node for directory listing order and non-recursive directory removal ([5058d78](https://github.com/yannelli/pi-rust/commit/5058d78e3d8257f38365a40c7ca3a28b2daacdb0))

## [0.1.6] - 2026-10-13

### Added

- **durable:** restore pi-durable ([5d236f1](https://github.com/yannelli/pi-rust/commit/5d236f143dda37172dfef20c8ce23151acb92dbd))

### Fixed

- **durable:** use the NTFS file index as the Windows watch identity ([49582d9](https://github.com/yannelli/pi-rust/commit/49582d938951a6e6d6f407521736869176221fc1))
- **durable:** map FSEvents real paths to the watched spelling, and fix Windows test expectations ([677804b](https://github.com/yannelli/pi-rust/commit/677804b93a37cef38801565da85abe785b554f3f))

## [0.1.5] - 2026-10-13

### Added

- **durable:** add JsonlStorage over the FileSystem capability ([e3ed422](https://github.com/yannelli/pi-rust/commit/e3ed422ceae1b3a96af5c5d0d2dea7669ffff456))
- **durable:** port the Session kernel, document definitions, and typed entries ([24a50b9](https://github.com/yannelli/pi-rust/commit/24a50b9855214eb89ce857d301750797559fd1db))
- **durable:** add the image processor on the image crate with EXIF orientation ([3173ba3](https://github.com/yannelli/pi-rust/commit/3173ba345d075ea3cfb92b56534efd7a076f2f5c))
- **durable:** add SqliteStorage over a portable database facade with bundled SQLite ([0188ba8](https://github.com/yannelli/pi-rust/commit/0188ba8e3a1af914b234681b7e251b8d584e374c))
- **durable:** add local file watcher and the execution env conformance suite ([9dbb321](https://github.com/yannelli/pi-rust/commit/9dbb3218bc47c69a5d0dfcf6bb49e1e12aa5b10f))
- **durable:** add LocalExecutionEnv shell with spills, timeouts, and process-tree kills ([295f7e2](https://github.com/yannelli/pi-rust/commit/295f7e2886a28109904ad89aab1bd6b6e4fb9314))
- **client:** port pi-client with Unix transport, discovery, and an in-process server test ([a4e3de8](https://github.com/yannelli/pi-rust/commit/a4e3de80c1c78c55083fc6050cf9bd303970a5cb))
- **durable:** add LocalExecutionEnv file system, decoders, line scanner, and truncation ([44fc2a9](https://github.com/yannelli/pi-rust/commit/44fc2a9bc004a66dcf554031fe638497bdb87cc6))
- **durable:** add Models trait, registry-backed model access, faux provider, and uuidv7 helpers ([dc6a23c](https://github.com/yannelli/pi-rust/commit/dc6a23cbb9e906b8f3417453981aad75ce435fd8))
- **durable:** add MemoryStorage and the storage conformance suite ([af55095](https://github.com/yannelli/pi-rust/commit/af550950001563bd0078a5927f189e48408ceb47))
- **server:** port pi-server router, Unix listener, and test harness ([c0e0a80](https://github.com/yannelli/pi-rust/commit/c0e0a80e93105dada4df38d8dcd57b5b0de01aca))
- **protocol:** port pi-protocol CBOR codec, framing, and envelopes ([2c6a270](https://github.com/yannelli/pi-rust/commit/2c6a2706ca489c0fe38367c46e9d8e33e049d8cd))
- **durable:** add testing module root ([da743b7](https://github.com/yannelli/pi-rust/commit/da743b7ec860812ee8fbe6c416eb9097c7ca1b4d))
- **durable:** add pi-durable crate with records, storage contract, and execution env interface ([a8c0a4b](https://github.com/yannelli/pi-rust/commit/a8c0a4b2b44d173f7f17316343e45f579581fe14))

### Fixed

- hold pi-durable for the next release ([d9c9038](https://github.com/yannelli/pi-rust/commit/d9c903881304ed0d80fbea781ca13be1d734366a))
- **client:** validate service calls before sending them ([0b31baf](https://github.com/yannelli/pi-rust/commit/0b31bafc0ad9a45538c7bf61dbf21f91632a4cbf))

## [0.1.4] - 2026-10-13

### Added

- **chord:** bundle facets with oxc and load them through QuickJS ([114d294](https://github.com/yannelli/pi-rust/commit/114d294bcff0e4bdba05298977a90aa6eeb54e5b))
- **chord:** read, check, and load facet bundle manifests and artifacts ([e7b5465](https://github.com/yannelli/pi-rust/commit/e7b546577656680613d0391537013ee1dbb72d07))
- **chord:** add pi-chord crate with JSON, delta, state, services, and facets ([8d2f451](https://github.com/yannelli/pi-rust/commit/8d2f4519b80fa8f431f89e08867f8acda2db5c18))
- **interactive:** ambient-credential login dialog, panic crash kind, and Termux helper tool warnings ([57c8aa9](https://github.com/yannelli/pi-rust/commit/57c8aa9a0af76b09cfc56c56fdb3e3b35ddfe120))
- **models:** compose extension providers like upstream, route queued input through input handlers, keep extension stacks ([7811114](https://github.com/yannelli/pi-rust/commit/781111404df05baafbdff9e56be437840a4303d9))
- **models:** validate models.json against the upstream schema with upstream error texts ([4a269e3](https://github.com/yannelli/pi-rust/commit/4a269e3981212d1af241b9678a07f6cff96f616c))

### Fixed

- **tools:** signal the process group directly on cancel, and make the bash cancel tests wait for progress ([8922b6c](https://github.com/yannelli/pi-rust/commit/8922b6ccbb5a44840830b4736ae4f81a2aa187b6))
- **chord:** drop settled tracker drafts and keep draft key order ([458e0a3](https://github.com/yannelli/pi-rust/commit/458e0a3703e1cb6b439ba5c0619a7fee9709dde4))
- **ai:** await payload hooks instead of blocking, and drop the 30s before_provider_request limit ([bf0b28e](https://github.com/yannelli/pi-rust/commit/bf0b28e8a16ddff61e0dbb97d719a6c4451daf0d))
- **session:** abort before session_shutdown, await the UI detach, and pass trust UIs to project_trust handlers ([cdf69fd](https://github.com/yannelli/pi-rust/commit/cdf69fd5c7cbe82e7c907bee3021ba5b2a300aa8))
- **cli:** match upstream startup timings, help branding, stdout takeover, and env overlay ([462792a](https://github.com/yannelli/pi-rust/commit/462792acd02d4b0e66c1925e16b25d0faf34251c))

## [0.1.3] - 2026-10-13

### Added

- **embedded:** add pi-embedded crate with in-process sessions, host adapters, and a C ABI for native hosts ([68f1bca](https://github.com/yannelli/pi-rust/commit/68f1bca2ebf93c77b724a6be27ff0dd9a1066b8c))
- **telemetry:** add pi-telemetry crate and thread telemetry context through pi-ai options ([96a0459](https://github.com/yannelli/pi-rust/commit/96a045902ad11358a3f730dd427d71ee0a63642d))

## [0.1.2] - 2026-10-13

### Fixed

- **agent:** await async listeners for each event before the loop continues ([e8b7168](https://github.com/yannelli/pi-rust/commit/e8b7168c392ee277d96e74bcb1a08e9b3289d9fc))

## [0.1.1] - 2026-10-13

### Added

- **interactive:** share concurrent catalog refreshes and name suspect extensions after a fatal error ([19bda11](https://github.com/yannelli/pi-rust/commit/19bda115d406d3af6b0d993537ad7bb3bd1bc0d6))
- **interactive:** close the interactive parity gaps ([2de194e](https://github.com/yannelli/pi-rust/commit/2de194e4d15caad0d93f5be957251e2ef09e5fa2))
- **extensions:** interactive extension UI, entry renderers, startup project trust, and tests ([d6ce03a](https://github.com/yannelli/pi-rust/commit/d6ce03ae2b366955926924d8023a6cfad747b2ee))
- **startup:** wire migrations, startup dialogs, signals, timings, and benchmark into main ([6681e24](https://github.com/yannelli/pi-rust/commit/6681e2479f0dd87f21625958d9dd14772fdf062d))
- **startup:** migrations, stop signal handling, startup dialogs, and crash terminal restore ([ce6055f](https://github.com/yannelli/pi-rust/commit/ce6055f824e4a91a5b2fba2c3ed85e378127c4a5))
- **ai:** pi-ai dev CLI with login and list ([6fe0006](https://github.com/yannelli/pi-rust/commit/6fe000610848debde4ea9642411d6c5ce2fcc3d5))
- **ai:** assistant message frame encoder and reducer ([aff2d4e](https://github.com/yannelli/pi-rust/commit/aff2d4e064fb459d82bc7e77bb592d6491be9780))
- **agent:** async event subscribers with the run's abort signal and an idle barrier ([1a94bee](https://github.com/yannelli/pi-rust/commit/1a94bee4939adbfa3e73939127bcc3d61489cb9a))
- **sdk:** tool options in CreateAgentSessionOptions and per-session bash environment ([5716371](https://github.com/yannelli/pi-rust/commit/571637136a48c326c34d77f8213aa1edc72af5fe))
- **tools:** pluggable read, write, edit, grep, find and ls backends ([e07f73c](https://github.com/yannelli/pi-rust/commit/e07f73ca028ab6d4a72d2c29f3e42b998714386b))
- **extensions:** RPC and ACP extension host, extension CLI flags in help ([bd194f0](https://github.com/yannelli/pi-rust/commit/bd194f0e005f495d4860c147e1a45f92273909b4))
- **acp:** end-to-end ACP tests, edit snapshots from the event stream, extension host binding ([5ec8bf7](https://github.com/yannelli/pi-rust/commit/5ec8bf792d35983de99168dbf2fcc29056c9bdb9))
- **acp:** Agent Client Protocol mode (pi --mode acp), ported from pi-acp ([c7a6b22](https://github.com/yannelli/pi-rust/commit/c7a6b22a19502a1e69f0f3f14a51d923ade619b7))
- **tui:** segment CJK and Thai text into dictionary words ([030bd0e](https://github.com/yannelli/pi-rust/commit/030bd0e821e41929af25ae8eff29c2e12bfd1a95))
- **ai:** support external account and impersonated ADC credentials for Vertex ([10f75d5](https://github.com/yannelli/pi-rust/commit/10f75d59d23b66ed8581a73ff234ed4ec052e438))
- **ai:** BedrockOptions MFA code hook reaches the AWS credential chain ([229c20c](https://github.com/yannelli/pi-rust/commit/229c20ce85ebfa8b0bf2146701c969538fab5c8f))
- **mcp:** extension-registered servers, overridden notices, connection ids, unsubscribe, server name in sign-in prompt ([4aa77d8](https://github.com/yannelli/pi-rust/commit/4aa77d8030e9f67807b14a3ecd37ef4ae3f71c5b))
- **ai:** refresh AWS SSO session tokens and prompt for MFA codes in assume-role profiles ([57c4e20](https://github.com/yannelli/pi-rust/commit/57c4e2046537a3269ca09170bb8457a26676ebe4))
- **ai:** tunnel the Codex WebSocket through the configured HTTP(S) proxy ([c46253e](https://github.com/yannelli/pi-rust/commit/c46253e03ac0e68c6e035d75fc2658a0b6f6d1aa))
- **ai:** per-call Vertex, Azure, Bedrock, reasoning summary, and pi-messages debug options ([2a8ecf3](https://github.com/yannelli/pi-rust/commit/2a8ecf35dc5d8200cf7b71eae6b2e65906965584))
- **js:** CommonJS and extension probing for module sources registered in memory ([5b189e3](https://github.com/yannelli/pi-rust/commit/5b189e341dff5cacd115b33557a7f40f12c5b157))
- **coding-agent:** wire pi update, crash hook, stdout guard, shell resolution, and startup timings ([d15499e](https://github.com/yannelli/pi-rust/commit/d15499e4fb859dbb6ad930c468dc6905760fd421))
- **js:** load module sources registered in memory, and webcrypto subtle.digest ([3d7d8b8](https://github.com/yannelli/pi-rust/commit/3d7d8b886853f757de7e1a73fb44e77c17fb4f36))
- **agent:** await an on_event hook for every loop event, with message_end replacement and ordered tool updates ([a31cc07](https://github.com/yannelli/pi-rust/commit/a31cc078f4e013442319ecc4beb3fbcf2591a719))
- **interactive:** full-screen interactive mode in place of the line REPL ([a0b6d7e](https://github.com/yannelli/pi-rust/commit/a0b6d7e5a31a91de9715f4add17a6f22faa55855))
- **coding-agent:** /llama session methods, llama.cpp models in the registry, and catalog startup tests ([641fe32](https://github.com/yannelli/pi-rust/commit/641fe32274f6cedc1a2af2fe6e04b69034e1555b))
- **rpc:** RPC mode, extension UI subprotocol, and RpcClient ([8a3a4c4](https://github.com/yannelli/pi-rust/commit/8a3a4c4a1ab4b5e4386f63ec634983b76a3e19b2))
- **coding-agent:** /mcp manager view over McpManager or the session ([13b5a27](https://github.com/yannelli/pi-rust/commit/13b5a27a3c134d5d310142c57ac0a171423bc70b))
- **coding-agent:** virtual model routing, cache warming, cache-miss notices, and dynamic catalogs in sessions ([2b679ff](https://github.com/yannelli/pi-rust/commit/2b679ffb45cf92cc187e106ea0de142455afc4a4))
- **coding-agent:** /llama view with Hugging Face search, progress, and LlamaUi bridge ([513b167](https://github.com/yannelli/pi-rust/commit/513b167b2d36c0671850d3c10bb7a95d4aa4db90))
- **js:** add assert, tty, constants, diagnostics_channel, and stream/consumers; run nextTick before microtasks ([95b49e5](https://github.com/yannelli/pi-rust/commit/95b49e5ba889dcecf381a30e6093d8a1cc38531f))
- **js:** add fetch, Headers, Request, Response, FormData, and web streams ([61df256](https://github.com/yannelli/pi-rust/commit/61df2562ebf06dded52faa7b287074d6b8e76dc6))
- **coding-agent:** re-export every dialog component at the module root ([f2477ad](https://github.com/yannelli/pi-rust/commit/f2477ad570156c57788697d8fd0353207ab73272))
- **js:** add child_process on tokio processes ([0953a24](https://github.com/yannelli/pi-rust/commit/0953a2441a7741def008ac6df2be0072d3f67422))
- **coding-agent:** config selector TUI for pi config on a terminal ([1fc8936](https://github.com/yannelli/pi-rust/commit/1fc8936624146206939bd2eefd36a4597978a13f))
- **coding-agent:** port the 3D pi logo and Armin easter eggs ([feaefad](https://github.com/yannelli/pi-rust/commit/feaefad615a1fc1fe8a165e301ddddcb58ccc239))
- **coding-agent:** port the Earendil announcement with its bundled image ([51d10fa](https://github.com/yannelli/pi-rust/commit/51d10faa4e472e9fd1ae5a55d130b684313ca55a))
- **coding-agent:** port the /arminsayshi animation ([079acda](https://github.com/yannelli/pi-rust/commit/079acda7f02adc5ce8a147aa9d98f0ec1fb0e28a))
- **coding-agent:** port the session tree selector and branch summary prompt flow ([859ae47](https://github.com/yannelli/pi-rust/commit/859ae470025032f87f41357a00c46b9bce69097d))
- **coding-agent:** session selector with search, scopes, rename, and delete ([ceb1d5a](https://github.com/yannelli/pi-rust/commit/ceb1d5a3b3ac26e380283f0ee5d41d82a21e0e82))
- **tui:** built-in walker for @ file search without fd, and TUI hand-over ([de67dba](https://github.com/yannelli/pi-rust/commit/de67dba45d93034a6c890c965cd9836e51a00fe6))
- **coding-agent:** settings selector with theme, warnings, and per-model thinking submenus ([3181a44](https://github.com/yannelli/pi-rust/commit/3181a443856a9d2e8af85fd5c31e689f17973880))
- **coding-agent:** login dialog, provider and Radius selectors, model and scoped-model selectors ([6120c5c](https://github.com/yannelli/pi-rust/commit/6120c5ca7fd827d8dc3fb511a4df64bad9bbb8fa))
- **interactive:** chat components, tool renderers, and footer data ([ca4a7e7](https://github.com/yannelli/pi-rust/commit/ca4a7e7c43e486a2c1b1330e8e4276c9142fdf33))
- **coding-agent:** user message selector for /fork ([576b422](https://github.com/yannelli/pi-rust/commit/576b42228d3e5c015bd0149cec77b70b4864cd0e))
- **coding-agent:** port the first-time setup dialog and startup check ([a666b14](https://github.com/yannelli/pi-rust/commit/a666b144d0893a4636ce294fdfe1961d7e47a7b9))
- **coding-agent:** tool registry and built-in MCP, codemode, and tool_search in AgentSession ([79b8d0b](https://github.com/yannelli/pi-rust/commit/79b8d0b6483c3a982efe104f1c0d1a13feba766d))
- **js:** add fs, fs/promises, os, crypto, and readline ([3331312](https://github.com/yannelli/pi-rust/commit/33313120bb67b7947a94b79cf22bf5d2f50a1283))
- **coding-agent:** extension selector, input, and editor dialogs and the trust selector ([e321b41](https://github.com/yannelli/pi-rust/commit/e321b41083402b787d10561bee86bbb74484518a))
- **coding-agent:** capitalized key text and dialog module layout ([a8c45b0](https://github.com/yannelli/pi-rust/commit/a8c45b0bc822b996244d2a07a77afc98d81a2c4a))
- **coding-agent:** app keybindings, dialog building blocks, and simple selectors ([dd578c7](https://github.com/yannelli/pi-rust/commit/dd578c7e4bdc9f80006a939ccbc4828a29560fb5))
- **js:** add buffer, url, querystring, string_decoder, web globals, and streams ([e20ea62](https://github.com/yannelli/pi-rust/commit/e20ea62f6e64a2d07b3e651bfc20cdd87aa9349e))
- **interactive:** selector host for dialogs in the editor slot ([f75d7d5](https://github.com/yannelli/pi-rust/commit/f75d7d5624b2200bc5b6e95835da0ce0556c7db6))
- **coding-agent:** self-update from GitHub release archives ([8cedd15](https://github.com/yannelli/pi-rust/commit/8cedd153f8dc93db6e60b879664ac2298077155a))
- **tui:** port the Markdown component with a marked-compatible lexer ([89ce42e](https://github.com/yannelli/pi-rust/commit/89ce42e0a292876ff0f584e5070b4221f6fb1701))
- **coding-agent:** package commands, package resources, and shared tool factories ([77b09a7](https://github.com/yannelli/pi-rust/commit/77b09a7dc25a64b2399458fbe328b44c42c307f1))
- **js:** add pi-js crate with QuickJS runtime, TypeScript loading, and module resolution ([5f0fbbc](https://github.com/yannelli/pi-rust/commit/5f0fbbc15a224f8e7859ea58144bb837884d61ca))
- **mermaid:** render Mermaid diagrams as terminal art and add Markdown transformers ([f26990d](https://github.com/yannelli/pi-rust/commit/f26990d1661b98ea27f0937b19a3769bcb220407))
- **tools:** powershell tool, shell operations, tool factories, and tool metadata ([d780519](https://github.com/yannelli/pi-rust/commit/d78051937c6412367a46fc127ea0c89dd1237018))
- **agent:** pass the turn model to tools through ToolContext ([8ec6c64](https://github.com/yannelli/pi-rust/commit/8ec6c64c3d447aea492f2353d00cb302accd171a))
- **coding-agent:** bug reports, crash log, startup timings, and stdout guard ([de4b52d](https://github.com/yannelli/pi-rust/commit/de4b52d468dfaba48c345a39346a25da011867e9))
- **tui:** port the multi-line editor and autocomplete providers ([0165bd2](https://github.com/yannelli/pi-rust/commit/0165bd2a72ebd4468ed21a3dc969fdd86a32fb73))
- **theme:** themes, system theme, theme controller, and syntax highlighting ([03487c8](https://github.com/yannelli/pi-rust/commit/03487c8a064f6eb436ab850c39446a384fe298f6))
- **packages:** pi package manager, manifest, and package subcommands ([3ea1e22](https://github.com/yannelli/pi-rust/commit/3ea1e22cbf647e74697e243e046389fd6dae1e3f))
- **coding-agent:** llama.cpp router provider, remote model catalogs, and platform helpers ([ab666f1](https://github.com/yannelli/pi-rust/commit/ab666f11151a6e4443a0dda2b08a1172792aceff))
- **agent:** base stream options and upstream steering drain on continue ([e7e86bc](https://github.com/yannelli/pi-rust/commit/e7e86bc0b53bc88a2fc97c78929ab858f6e383f9))
- **agent:** remote stream proxy (streamProxy) ([c8a8118](https://github.com/yannelli/pi-rust/commit/c8a8118c4b6e8e1dc8f45698c0adfddca21c77d5))
- **tui:** port the LaTeX to Unicode renderer ([06e3d00](https://github.com/yannelli/pi-rust/commit/06e3d005a90edadb132d5a0e096f5d507f2925f2))
- **coding-agent:** agent session, runtime, and services for every mode ([83c5315](https://github.com/yannelli/pi-rust/commit/83c5315befb58ca6b0c8425bbd5e56e400db1e6d))
- **agent:** shared tool model, registry, nested tool calls, and validation parity ([d426b94](https://github.com/yannelli/pi-rust/commit/d426b949fbae3e2cd62cf46ea27156bf8d91ea03))
- **tui:** port Text, TruncatedText, Spacer, Box, Image, MouseRegion, SelectList, SettingsList, and loaders ([bbf50ba](https://github.com/yannelli/pi-rust/commit/bbf50bac0508237f46f915ddb0a63ce4e7053886))
- **agent:** declare tool loadout changes in transcript system messages ([c7c871d](https://github.com/yannelli/pi-rust/commit/c7c871d3ab73268b31c17a3055b4fac56c13ef8b))
- **agent:** finish_turn, prepare_request, and prepare_next_turn hooks ([08eb36e](https://github.com/yannelli/pi-rust/commit/08eb36e6d205818c8160ba6be1884c41ee58f63d))
- **mcp:** pi mcp add, remove, list, login, and logout as library functions ([f0e07d8](https://github.com/yannelli/pi-rust/commit/f0e07d8a0d572bc032fbdaca1e648bfd4f9eb506))
- **mcp:** tool adapters, resource tools, servers section, and session manager ([386311a](https://github.com/yannelli/pi-rust/commit/386311ac3e338858844cba843f9632a84e13b87d))
- **ai:** constrained sampling and Copilot headers for openai-completions ([b707987](https://github.com/yannelli/pi-rust/commit/b7079878356498703378704820df5f54c06a25fc))
- **ai:** openai-responses service tier option and tier pricing ([1f10f1e](https://github.com/yannelli/pi-rust/commit/1f10f1ed67f227173fd12765c89ea0c8fd992ef6))
- **ai:** constrained sampling, Copilot headers, and workload identity federation in core adapters ([81f6c1f](https://github.com/yannelli/pi-rust/commit/81f6c1fc6bfaf076bf01895b27fdf2eda310606a))
- **tui:** port Input component and add test component ports ([e1b4ca7](https://github.com/yannelli/pi-rust/commit/e1b4ca77c88ebaf795d556be0897c1f35ee3e82c))
- **mcp:** server connections, OAuth credential store, refresh, and sign-in ([236b5bc](https://github.com/yannelli/pi-rust/commit/236b5bcb739284fdb232ef3a3e0005a88e135816))
- **ai:** openai-completions parity with upstream ([76a53b4](https://github.com/yannelli/pi-rust/commit/76a53b494073a1a5752df4f95c9a7052aa87d04d))
- **coding-agent:** model selection, CLI flags, auth command, and auto retry ([7666ca6](https://github.com/yannelli/pi-rust/commit/7666ca6505830e125df04a1a6e6f332b35f4562f))
- **coding-agent:** settings manager with typed keys and upstream merge rules ([35580c9](https://github.com/yannelli/pi-rust/commit/35580c988c5267fda24719b2fc6a2ec76e602eb1))
- **ai:** auth.json credential store, auth resolver, env keys, and models.json extras ([8e319c7](https://github.com/yannelli/pi-rust/commit/8e319c7d9c8d08029d51bcef6e9b79f7d1899c42))
- **tui:** add pi-tui crate with renderer, terminal, keys, utils, colors, and images ([c3b6d0b](https://github.com/yannelli/pi-rust/commit/c3b6d0be818d599dba23398d4b9219b89a725f5f))
- **ai:** anthropic mid-conversation system messages, native tool changes, and managed effort ([a715cac](https://github.com/yannelli/pi-rust/commit/a715cac229b11ab7201b3f807fd46803461b0d41))
- **ai:** openai-codex-responses over SSE and cached WebSockets ([8e187ae](https://github.com/yannelli/pi-rust/commit/8e187ae9363711ad13632c437e537eb989bc304b))
- **ai:** classifier and image generation APIs ([5c014ec](https://github.com/yannelli/pi-rust/commit/5c014ec968a83a9d88de5f8a64eb76cd5c66c9fc))
- **ai:** azure-openai-responses provider and system message opt-in ([f5db614](https://github.com/yannelli/pi-rust/commit/f5db614f68417d4939b52614cbfc7c6fde2afef0))
- **ai:** JSON repair, surrogate escapes, and provider attribution headers ([ae64827](https://github.com/yannelli/pi-rust/commit/ae64827dc83a1981c115cc0e212e2ac920c9b54b))
- **mcp:** mcp.json config, value resolution, tool naming, result truncation, and server log ([4cdf620](https://github.com/yannelli/pi-rust/commit/4cdf620d78129653ddc9190971dfe63b2ad9b238))
- **ai:** pi-messages provider for the Radius gateway protocol ([ab1c6d2](https://github.com/yannelli/pi-rust/commit/ab1c6d24864dec1fc9c19528a146ecfc5398c624))
- **coding-agent:** clipboard file paths, pasted image files, and read tool model notes ([9bc2460](https://github.com/yannelli/pi-rust/commit/9bc24601d722c8098788e3afc5623073896be8d7))
- **ai:** openai-responses mid-conversation system messages and tool additions ([6349de1](https://github.com/yannelli/pi-rust/commit/6349de1dbf0c608296999a90b2e7b7d540b557d9))
- **session:** upstream session tree, entry types, and coding agent message roles ([7436482](https://github.com/yannelli/pi-rust/commit/7436482d15e555c4f4cb779bff32edbb5b000215))
- **ai:** port OAuth login flows and helpers ([57029c7](https://github.com/yannelli/pi-rust/commit/57029c7ceb8117252fe2cea527f68aebca06d442))
- **codemode:** codemode tool, host trait, models globals, and BM25 tool search ([851e910](https://github.com/yannelli/pi-rust/commit/851e910243e29d9554557a880699cb78d8603d27))
- **ai:** google-generative-ai, google-vertex, and mistral-conversations providers ([4014d2b](https://github.com/yannelli/pi-rust/commit/4014d2bfd2fd5c498aa7000b969b1af155579bfe))
- **coding-agent:** HTML and JSONL export, share, clipboard, and image resizing ([80b66eb](https://github.com/yannelli/pi-rust/commit/80b66eb4532aee847f91c135b0ab14b95a54e6d8))
- **ai:** Cloudflare Workers AI and AI Gateway URL templates and gateway auth ([0a223f4](https://github.com/yannelli/pi-rust/commit/0a223f4c750b041db0dbb583b019c4a59765978f))
- **ai:** bedrock-converse-stream with SigV4, event-stream framing, and the AWS credential chain ([d4e6de1](https://github.com/yannelli/pi-rust/commit/d4e6de1679d631ba7e471078c588fcb8f6cf579d))
- **ai:** github-copilot dynamic request headers ([5847428](https://github.com/yannelli/pi-rust/commit/5847428f2ef44b9e12a487f66130471cb46ce36d))
- **ai:** port constrained sampling with strict schemas and grammar tools ([f2ab040](https://github.com/yannelli/pi-rust/commit/f2ab040828190954c89aa7589b0e79a625cdeebc))
- **ai:** bundle every upstream provider and model type ([4af2415](https://github.com/yannelli/pi-rust/commit/4af241518f2ed2149eaa4ff8432569a8642b300b))
- **xtask:** generate the bundled model catalog from upstream data ([a806709](https://github.com/yannelli/pi-rust/commit/a806709ef7bec65c45b51b5abba51db6bf800f36))
- **mcp:** MCP client, stdio and streamable HTTP transports, and OAuth flow ([00b523b](https://github.com/yannelli/pi-rust/commit/00b523bac0d6ae15956e64a9d735c2d4b566ba73))
- **ai:** deferred responses, system message opt-in, and transcript tool resolution ([d5435bd](https://github.com/yannelli/pi-rust/commit/d5435bddec9f3872c5d7d860d47d83f30aa70606))
- **resources:** skills, prompt templates, project trust, and resource loader ([e3f2c47](https://github.com/yannelli/pi-rust/commit/e3f2c477389ac18f89da139e639b2b605cb59b3b))
- **codemode:** QuickJS sandbox, source options, and declarations ([1f862b8](https://github.com/yannelli/pi-rust/commit/1f862b82302d3534798e1a196993560f090a570e))
- **ai:** HTTP transport, provider retries, and request driver ([bd5c252](https://github.com/yannelli/pi-rust/commit/bd5c252a81ab66c82d7890ea1287f8b07236b04a))

### Fixed

- **extensions:** deliver detached events in the order they happen ([8c60ce3](https://github.com/yannelli/pi-rust/commit/8c60ce3250abbe588f01f1c96fa625857ebd13db))
- **ai:** treat a Windows lock directory pending deletion as busy ([002b59a](https://github.com/yannelli/pi-rust/commit/002b59a171a075d695cb135a5e7de55f83911f7f))
- **extensions:** settle response and stream hooks before passing stream events on ([f79ec65](https://github.com/yannelli/pi-rust/commit/f79ec659456945702319f41d420da1a639818355))
- **windows:** larger main stack, absolute module specifiers, and test paths ([a987df7](https://github.com/yannelli/pi-rust/commit/a987df7dfee408899d1cab396b8790381c998c74))
- **extensions:** deliver provider response and stream events in order ([190ccb0](https://github.com/yannelli/pi-rust/commit/190ccb02d5f1e66a771a9ebcb3d97e387e7b0d02))
- **acp:** treat rooted paths as absolute like Node and fix Windows and MCP test races ([86a0d4f](https://github.com/yannelli/pi-rust/commit/86a0d4fd7230d4e84ae7e7dc2e3ec1ac255845b6))
- **ci:** make path, key-hint, and flash-timing tests portable to Windows and macOS ([6a4a42f](https://github.com/yannelli/pi-rust/commit/6a4a42f6fc37ae62ac0ef1d2de8a3b1c1c38a076))
- **ci:** isolate session tests from the host home, keep LF checkouts, and optimize QuickJS in debug builds ([d776b12](https://github.com/yannelli/pi-rust/commit/d776b1254d6f3dca89fc092eeb493c3de148fad1))
- **ci:** gate unix-only test helpers, raise the codemode JS stack limit, and report compaction events on failure ([d5a5c29](https://github.com/yannelli/pi-rust/commit/d5a5c29dc33e3f22ebad02906d48301ebaf8d81c))
- **coding-agent:** show the server name in the interactive MCP sign-in prompt ([079c0bc](https://github.com/yannelli/pi-rust/commit/079c0bc798fbc5d5ec8da262cb3ce5eaef8d0642))
- **coding-agent:** request headers win over provider headers before attribution merge ([643c07b](https://github.com/yannelli/pi-rust/commit/643c07b040765f6b7081113080e19778bb3511b8))
- **rpc:** send only upstream session events to RPC clients ([39f76ce](https://github.com/yannelli/pi-rust/commit/39f76ced79dd9735c16df852324f1efd0316ce0d))
- **rpc:** detach built-in notices from sessions RPC mode stops serving ([f07fff2](https://github.com/yannelli/pi-rust/commit/f07fff28826a7a00261d6c9219e45a2428f916c6))
- **js:** build child_process and its tests on Windows ([385a17b](https://github.com/yannelli/pi-rust/commit/385a17b50fdfc352e132ef22c3ec90a1b3fae2f3))
- **tui:** guard yank-pop against a moved cursor ([ffc1164](https://github.com/yannelli/pi-rust/commit/ffc1164f311fcce9d577a28c2642a3149ad5f473))
- **mcp:** build the fake server and stdio tests on Windows ([8cfe82a](https://github.com/yannelli/pi-rust/commit/8cfe82af55a956b27c9496eb169eb8ea02ea1ef9))
- **compaction:** treat length stops that fill the window as overflow ([d79d6bd](https://github.com/yannelli/pi-rust/commit/d79d6bd46846e3d297f3ec74d8349aa5b50517b2))
- **codemode:** return without waiting for the VM teardown and stop workers of dropped runs ([950b8a6](https://github.com/yannelli/pi-rust/commit/950b8a679de57b8c53247ae7eb12d36ed11d2490))
- **ai:** match upstream login cancel message ([7b0ce5a](https://github.com/yannelli/pi-rust/commit/7b0ce5a75b155659e5babe9f54031013386f261a))

## [0.1.0] - 2026-10-12

### Added

- Rust port of the pi agent harness ([4170ecd](https://github.com/yannelli/pi-rust/commit/4170ecda8928b4a9e0b31b3a83d596dc1bee446f))
- scaffold pi-rust workspace with pi-ai contracts ([5a3bca1](https://github.com/yannelli/pi-rust/commit/5a3bca1cc259b4a6095ca24feeed67e4a18a6f92))
