// Next runs this before it reads the address and React starts the app; see
// `lib/workbench/kept-fragment.ts` for why its history writes are changed from here.
import { keepFragment } from "@/lib/workbench/kept-fragment";

keepFragment(window);
