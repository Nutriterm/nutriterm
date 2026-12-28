import { useState, type InputHTMLAttributes } from "react";

const limits = {
  "Meal name": 60,
  "Template name": 120,
  "Food name": 180,
  "Recipe name": 180,
  "Brand": 90,
  "Serving name": 50,
  "Activity name": 250,
  "Daily note": 10000,
} as const;
type Field = keyof typeof limits;

// Rust counts Unicode scalars. HTML maxLength counts UTF-16 units instead
// and silently truncates pasted names containing emoji.
export function limitError(label: Field, text: string, original?: string) {
  if (original !== undefined && text === original) return "";
  const length = Array.from(label === "Daily note" ? text : text.trim()).length;
  return length > limits[label] ? `${label} must be ${limits[label]} characters or fewer (${length} entered).` : "";
}

export function NameInput({ label, defaultValue = "", ...props }: InputHTMLAttributes<HTMLInputElement> & {
  label: Field; defaultValue?: string;
}) {
  const [message, setMessage] = useState("");
  return <>
    <input {...props} defaultValue={defaultValue} aria-invalid={!!message}
      onChange={event => {
        const error = limitError(label, event.target.value, defaultValue);
        event.currentTarget.setCustomValidity(error);
        setMessage(error);
      }} />
    {message && <small role="alert">{message}</small>}
  </>;
}
