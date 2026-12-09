import type { Metadata, Viewport } from "next";
// Bundled, as in the app: nothing is fetched from a font service.
import "@fontsource-variable/inter";
import "@fontsource-variable/geist-mono";
import "./globals.css";

// Where the page is served, so the picture's address is absolute: Vercel names the
// production domain at build time; elsewhere it stays relative.
const SITE = process.env.VERCEL_PROJECT_PRODUCTION_URL
  ? `https://${process.env.VERCEL_PROJECT_PRODUCTION_URL}`
  : "http://localhost:3300";

export const metadata: Metadata = {
  metadataBase: new URL(SITE),
  title: "Disrupt: an open-source workbench for robot data",
  description:
    "Disrupt opens foxglove_bridge, rosbridge and recordings (MCAP, ROS 1 and 2 bags, ULog) with the panels you already use, opens your existing layouts, and runs a data platform on your own machines. Free and open source, for macOS and Linux.",
  // Made by scripts/make-og.mjs.
  openGraph: {
    images: [{ url: "/og.png", width: 1200, height: 630, alt: "Disrupt" }],
  },
  twitter: { card: "summary_large_image", images: ["/og.png"] },
};

export const viewport: Viewport = { themeColor: "#ffffff" };

export default function RootLayout({
  children,
}: {
  children: React.ReactNode;
}) {
  return (
    <html lang="en">
      <body>
        {/* Without scripts the first screen would never lift: the page shows at once. */}
        <noscript
          // biome-ignore lint/security/noDangerouslySetInnerHtml: a fixed style, no input
          dangerouslySetInnerHTML={{
            __html:
              "<style>.page-loader{display:none}html{overflow:auto!important}.rise-once,.appear-once{animation-play-state:running!important}</style>",
          }}
        />
        {children}
      </body>
    </html>
  );
}
