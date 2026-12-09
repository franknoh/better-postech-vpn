// Static export. `BASE_PATH` lets a future GitHub Pages deployment serve the
// site from a sub-path (e.g. /better-postech-vpn) without code changes.
const basePath = process.env.BASE_PATH ?? "";

/** @type {import('next').NextConfig} */
const nextConfig = {
  output: "export",
  trailingSlash: true,
  images: { unoptimized: true },
  basePath,
  transpilePackages: ["@bpvpn/ui"],
  reactStrictMode: true,
  poweredByHeader: false,
};

export default nextConfig;
