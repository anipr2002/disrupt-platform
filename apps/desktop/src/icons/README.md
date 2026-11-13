# Icons

The app uses one icon set: the **bulk** style of Neaticons' free Essential set, 180
icons drawn on a 24-pixel grid in two tones. Do not add icons from anywhere else.

`bulk/` holds the icons exactly as Figma exported them. The app does not load these
files. `src/components/icons/bulk.generated.ts` is made from them, with the colour
replaced by the text colour around each icon so it follows the UI's greys and states.

## Using one

```tsx
import { MagnifierIcon } from "@/components/icons/bulk.generated";

<MagnifierIcon className="size-4 text-zinc-400" />
```

Every icon is named after its file in PascalCase with `Icon` on the end. Open
`/design/icons` in the running app to see them all with their names.

## Updating them

1. Export the frame "Essential-Bulk / Light - Bulk" from the Figma file as SVG, one
   file per icon, named as the icon is named in Figma in lower case. The file is
   "Neaticons - Free Essential Icons (Community)", key `2RV3llzZI2x4nljPJxhpBb`; the
   images endpoint of Figma's REST API with `format=svg&svg_include_id=false` does it.
2. Replace the files in `bulk/`.
3. Run `UPDATE_ICONS=1 pnpm --filter @disrupt/desktop test` to rewrite the generated
   file, then `pnpm test` to check it.

The converter refuses anything it does not understand, such as a second colour or a
gradient, so an export that changed shape fails loudly instead of drawing wrongly.

## Licence

From the "Terms" frame of the Figma file: the icons may be used and changed in
projects, but "you are not permitted to sale NeatIcons Free Icons", and customised
icons "can't be shared or sale on their own". Shipping them inside this app is fine.
Publishing this folder on its own would not be. If this repository is ever made
public, check the terms again first. More at https://neaticons.pro/.
