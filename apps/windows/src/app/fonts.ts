import local from "next/font/local";

const inter = local({ src: "../fonts/Inter.ttf", variable: "--font-inter", weight: "100 900" });
const tamil = local({ src: "../fonts/NotoSansTamil.ttf", variable: "--font-tamil", weight: "100 900", declarations: [{ prop: "unicode-range", value: "U+0B80-0BFF, U+200C-200D, U+25CC" }] });

export const fonts = `${inter.variable} ${tamil.variable}`;
