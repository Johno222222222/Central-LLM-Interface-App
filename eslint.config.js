import js from "@eslint/js";
import tseslint from "typescript-eslint";

export default tseslint.config(
  {
    ignores: ["dist/**", "node_modules/**", "src-tauri/**", "target/**", "crates/**", "scripts/**"],
  },
  js.configs.recommended,
  ...tseslint.configs.recommended,
);
