import stylistic from "@stylistic/eslint-plugin";
import ts from "typescript-eslint";
export default [
    {
        files: ["**/*.{js,mjs,ts}"],
        plugins: { "@stylistic": stylistic },
        languageOptions: { parser: ts.parser },
        rules: {
            "@stylistic/brace-style": ["error", "allman", { allowSingleLine: true }],
            "@stylistic/indent": ["error", 4],
            "@stylistic/no-trailing-spaces": "error",
        },
    },
];
