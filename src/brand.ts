/**
 * All branding lives here so it can be changed in one place.
 * Nothing else in the app should hard-code the product name or colours.
 */
export const brand = {
  name: "MoonFros Player",
  shortName: "MoonFros",
  maker: "Tentuitive Studios",
  slogan: "You shall not buffer.",
  palette: {
    night: "#07080f",
    deep: "#0e1120",
    surface: "#161a2b",
    moon: "#dfeaff",
    accent: "#7aa2ff",
    accentGlow: "#a9c4ff",
    ember: "#ffb46b",
  },
} as const;

export type Brand = typeof brand;
