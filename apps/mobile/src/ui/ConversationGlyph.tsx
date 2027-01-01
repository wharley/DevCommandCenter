/** The balloon a conversation without a project has where a task has its project's mascot. */
import Feather from "@expo/vector-icons/Feather";
import { View } from "react-native";
import { useTheme } from "../theme";

export function ConversationGlyph({ size = 30, icon = "message-circle" }: { size?: number; icon?: "message-circle" | "folder-plus" }) {
	const { color } = useTheme();
	return (
		<View
			accessible={false}
			importantForAccessibility="no-hide-descendants"
			style={{
				width: size,
				height: size,
				borderRadius: Math.round(size / 3.5),
				alignItems: "center",
				justifyContent: "center",
				backgroundColor: color.chip,
			}}
		>
			<Feather name={icon} size={Math.round(size * 0.52)} color={color.mute} />
		</View>
	);
}
