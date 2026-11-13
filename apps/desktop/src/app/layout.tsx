import type { Metadata } from "next";
// Inter ships inside the app. Nothing is fetched from a font service, so the app
// builds and runs with no network.
import "@fontsource-variable/inter";
// The face for numbers people read off the screen; see NUMBER in components/ui/styles.
import "@fontsource-variable/geist-mono";
import "./globals.css";

export const metadata: Metadata = {
  title: "Disrupt",
  description: "Robotics workbench",
};

export default function RootLayout({
  children,
}: {
  children: React.ReactNode;
}) {
  return (
    <html lang="en" className="h-full antialiased">
      <body className="h-full tracking-tight">{children}</body>
    </html>
  );
}
