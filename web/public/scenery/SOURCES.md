# Landscape theme photo sources

Background photos for the landscape themes. All are public domain, so no attribution is required; the sources are
listed for traceability. NASA imagery is not copyrighted, but NASA's media guidelines ask that it not be used to imply
NASA endorsement. Each file was cropped to 16:9, resized to 2560×1440 (or kept at the source size
when that is smaller, never below 1920×1080) and re-encoded as WebP. `thumbs/` holds 64×64 swatches for the theme picker.

Nothing covers these photos (no scrim or panels); text stays readable through light colours with a dark halo, and
`web/scenery.test.mjs` checks that every landscape theme keeps that halo and that each photo is at least Full HD.

| File | Theme | Source | Author | Licence |
|---|---|---|---|---|
| `rungsuong.webp` | Rừng sương | [`File:Misty Forest Ferns (51862697700).jpg`](https://commons.wikimedia.org/wiki/File:Misty_Forest_Ferns_(51862697700).jpg) | ShenandoahNPS (Shenandoah National Park, U.S. National Park Service) | Public domain |
| `hoguong.webp` | Hồ gương | [`File:Lake Matheson reflection of Mount Tasman and Aoraki Mount Cook.jpg`](https://commons.wikimedia.org/wiki/File:Lake_Matheson_reflection_of_Mount_Tasman_and_Aoraki_Mount_Cook.jpg) | Pseudopanax at English Wikipedia | Public domain |
| `bienbinhminh.webp` | Biển bình minh | [NASA Image Library `KSC-20200715-PH-JBS01_0019`](https://images.nasa.gov/details/KSC-20200715-PH-JBS01_0019) "Creative Photography - Sunrise; Beach Restoration", Kennedy Space Center | NASA/Ben Smegelsky | Public domain (NASA) |
| `cucquang.webp` | Cực quang | [NASA Image Library `iss072e159172`](https://images.nasa.gov/details/iss072e159172) "The aurora borealis blankets the Earth", photographed from the ISS | NASA (ISS Expedition 72 crew) | Public domain (NASA) |
| `nganha.webp` | Dải Ngân Hà | [NASA Image Library `KSC-20191031-PH-GEB01_0003`](https://images.nasa.gov/details/KSC-20191031-PH-GEB01_0003) "Creative Photography - Night Sky", Kennedy Space Center | NASA/Glenn Benson | Public domain (NASA) |
| `tinhvan.webp` | Tinh vân | [NASA Image Library `carina_nebula`](https://images.nasa.gov/details/carina_nebula) "Cosmic Cliffs" in the Carina Nebula, James Webb Space Telescope NIRCam (2000×1158 source, so 2000×1125 here) | NASA, ESA, CSA, STScI | Public domain (NASA) |

## Looping videos (`video/`)

On desktop and Wi-Fi each landscape theme plays a short looping video instead of the still photo (see
`web/src/components/SceneryBackdrop.tsx`); phones on mobile data, data saver and reduced motion keep the photo. The
clips come from Pixabay under the [Pixabay Content License](https://pixabay.com/service/license-summary/): free to use,
no attribution required (credited here anyway), not to be redistributed on their own. Each clip was cut to a few
seconds, crossfaded so the end flows into the start, scaled to 1920×1080 without audio and re-encoded as H.264 MP4.

| File | Theme | Pixabay video | Author |
|---|---|---|---|
| `video/rungsuong.mp4` | Rừng sương | [Netherlands, sun rays, misty forest (382580)](https://pixabay.com/videos/netherlands-sun-rays-misty-forest-382580/) | Matthias_Groeneveld |
| `video/hoguong.mp4` | Hồ gương | [Mountains, lake, autumn (188595)](https://pixabay.com/videos/mountains-lake-autumn-188595/) | Kanenori |
| `video/bienbinhminh.mp4` | Biển bình minh | [Sunrise, sea, ocean (199001)](https://pixabay.com/videos/sunrise-sea-ocean-waves-beach-199001/) | Matthias_Groeneveld |
| `video/cucquang.mp4` | Cực quang | [Northern lights, aurora borealis (213425)](https://pixabay.com/videos/northern-lights-aurora-borealis-213425/) | TungArt7 |
| `video/nganha.mp4` | Dải Ngân Hà | [Starry sky, mountains, Milky Way (169951)](https://pixabay.com/videos/starry-sky-mountains-milky-way-169951/) | Kanenori |
| `video/tinhvan.mp4` | Tinh vân | [Nebula, space, universe (217932)](https://pixabay.com/videos/nebula-space-universe-galaxy-stars-217932/) | olenchic |
