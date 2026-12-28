import { HomeDataProvider } from "@/screens/homeData";
import { NewTaskProvider } from "@/screens/newTask/NewTaskProvider";
import { useTheme } from "@/theme";
import { sheetOptions } from "@/ui/surfaces";
import { Stack } from "expo-router";

/** The home and its project sheet share one data provider (scan, workspaces, catalog, scope) and the new-task composer. */
export default function HomeLayout() {
	const { color } = useTheme();
	return (
		<HomeDataProvider>
			<NewTaskProvider>
				<Stack screenOptions={{ headerShown: false, contentStyle: { backgroundColor: color.bg } }}>
					<Stack.Screen name="index" />
					<Stack.Screen name="scope" options={sheetOptions(color)} />
				</Stack>
			</NewTaskProvider>
		</HomeDataProvider>
	);
}
