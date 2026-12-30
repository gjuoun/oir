// Field: visible label + Input + optional error/help line under it.
import type { InputRef } from "nsh";
import { signal, Text, View } from "nsh";
import type { ViewRef } from "nsh";
import { Input } from "nsh/base";

export function Field(props: {
	label: string;
	value: string;
	onChange: (value: string) => void;
	error?: string | null;
	help?: string;
	masked?: boolean;
	keyboardType?: "default" | "decimal-pad" | "email-address" | "url";
	returnKeyType?: "next" | "done";
	onSubmit?: () => void;
	ref?: (input: InputRef) => void;
}) {
	const line = signal<ViewRef>();
	const message = () => props.error ?? props.help;
	return (
		<View class="gap-1.5">
			<Text class="text-sm font-medium text-foreground">{props.label}</Text>
			<Input
				ref={props.ref}
				value={props.value}
				onChange={({ value }) => props.onChange(value)}
				onSubmit={() => props.onSubmit?.()}
				accessibilityLabel={props.label}
				accessibilityState={{ invalid: !!props.error }}
				accessibilityDescribedBy={message() ? (line() ?? null) : null}
				masked={props.masked}
				keyboardType={props.keyboardType}
				returnKeyType={props.returnKeyType}
				class={`h-8 rounded-md border px-3 text-sm text-foreground ${
					props.error ? "border-destructive" : "border-input focus-visible:border-ring"
				}`}
			/>
			<If when={message()}>
				<Text
					ref={line}
					class={`text-xs ${props.error ? "text-destructive" : "text-muted-foreground"}`}
				>
					{message()}
				</Text>
			</If>
		</View>
	);
}
