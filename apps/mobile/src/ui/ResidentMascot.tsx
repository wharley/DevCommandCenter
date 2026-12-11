/**
 * A resident agent's mascot, the desktop's clay body (`clayMascotSvg`),
 * moving as the mockup has it: it bobs while working, leans while it needs
 * you and hops once done. The shadow under it and the badge on its corner
 * stay put.
 * Small ones (under 32) and a system that asks for less motion hold still.
 */
import {
	CLAY_STILL_BELOW,
	clayMascotSvg,
	clayPoseOf,
	type ClayBadge,
	type ClayInks,
	type ClayPose,
	type ResidentAgentAvatar,
	type ResidentAgentState,
} from "@dcc/mobile-core";
import { useEffect, useMemo } from "react";
import { View } from "react-native";
import Animated, {
	Easing,
	cancelAnimation,
	useAnimatedStyle,
	useReducedMotion,
	useSharedValue,
	withRepeat,
	withTiming,
} from "react-native-reanimated";
import { SvgXml } from "react-native-svg";
import { useTheme, type Palette } from "@/theme";

/** The mockup's loops: `bob` .9 s, `lean` 1.8 s, `hop` 2.4 s. */
const LOOP_MS: Partial<Record<ClayPose, number>> = { working: 900, needsYou: 1800, done: 2400 };

function inksOf(color: Palette): ClayInks {
	return {
		ground: color.bg,
		attention: color.waitFill,
		success: color.accent,
		failure: color.danger,
		running: color.info,
		muted: color.chip,
		mutedFg: color.mute,
	};
}

/** Linear between keyframes `[at, value]`, the first at 0 and the last at 1. */
function keys(t: number, frames: [number, number][]): number {
	"worklet";
	for (let index = 1; index < frames.length; index++) {
		const [a, va] = frames[index - 1]!;
		const [b, vb] = frames[index]!;
		if (t <= b) return va + (vb - va) * (b > a ? (t - a) / (b - a) : 1);
	}
	return frames[frames.length - 1]?.[1] ?? 0;
}

export function ResidentMascot({
	avatar,
	state,
	pose: poseOverride,
	badge: badgeOverride,
	size = 32,
}: {
	avatar: Pick<ResidentAgentAvatar, "shape" | "color">;
	state: ResidentAgentState;
	/** In place of the state's own (`done` on a finished card). */
	pose?: ClayPose;
	badge?: ClayBadge | null;
	size?: number;
}) {
	const { scheme, color } = useTheme();
	const dark = scheme === "dark";
	const own = clayPoseOf(state);
	const pose = poseOverride ?? own.pose;
	const badge = badgeOverride === undefined ? own.badge : badgeOverride;
	const look = useMemo(
		() => ({ shape: avatar.shape, color: avatar.color, dark, pose, badge, inks: inksOf(color) }),
		[avatar.shape, avatar.color, dark, pose, badge, color],
	);
	const body = useMemo(() => clayMascotSvg(look, size, "body"), [look, size]);
	const shadow = useMemo(() => clayMascotSvg(look, size, "shadow"), [look, size]);
	const corner = useMemo(() => (badge ? clayMascotSvg(look, size, "badge") : null), [look, size, badge]);
	const reduced = useReducedMotion();
	const loop = size < CLAY_STILL_BELOW || reduced ? undefined : LOOP_MS[pose];
	const phase = useSharedValue(0);
	useEffect(() => {
		cancelAnimation(phase);
		phase.value = 0;
		if (!loop) return;
		phase.value = withRepeat(withTiming(1, { duration: loop, easing: Easing.linear }), -1, false);
		return () => cancelAnimation(phase);
	}, [loop, phase]);
	const unit = size / 100;
	const style = useAnimatedStyle(() => {
		const t = phase.value;
		if (pose === "working") {
			const bob = (t * 2) % 1;
			return {
				transform: [
					{ translateY: keys(bob, [[0, 0], [0.25, -2.5], [0.5, 0], [0.75, -2.5], [1, 0]]) * unit },
					{ rotate: `${keys(bob, [[0, 0], [0.25, -3], [0.5, 0], [0.75, 3], [1, 0]])}deg` },
				],
			};
		}
		if (pose === "needsYou") {
			const wave = (1 - Math.cos(t * Math.PI * 2)) / 2;
			return { transform: [{ rotate: `${-4 * wave}deg` }, { scale: 1 + 0.05 * wave }] };
		}
		if (pose === "done") {
			return {
				transform: [
					{ translateY: keys(t, [[0, 0], [0.78, 0], [0.86, -7], [0.94, 0], [1, 0]]) * unit },
					{ scaleY: keys(t, [[0, 1], [0.7, 1], [0.78, 0.9], [0.86, 1.04], [0.94, 0.96], [1, 1]]) },
				],
			};
		}
		return { transform: [] };
	}, [pose, unit]);
	return (
		<View style={{ width: size, height: size }}>
			<SvgXml xml={shadow} width={size} height={size} style={{ position: "absolute" }} />
			<Animated.View style={[{ width: size, height: size, transformOrigin: "50% 88%" }, style]}>
				<SvgXml xml={body} width={size} height={size} />
			</Animated.View>
			{corner ? <SvgXml xml={corner} width={size} height={size} style={{ position: "absolute" }} /> : null}
		</View>
	);
}
