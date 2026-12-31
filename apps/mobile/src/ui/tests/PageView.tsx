/**
 * The page's picture under the person's finger: a tap clicks, a drag
 * scrolls. Two layers, so a new picture shows only once it is ready and the
 * page never blinks.
 */
import { type PagePicture, pagePoint, pageScale, type Point, type Size } from "@dcc/mobile-core";
import { useEffect, useMemo, useRef, useState } from "react";
import { Image, PanResponder, StyleSheet, View } from "react-native";
import { alpha, useTheme } from "../../theme";

/** A finger never holds still: less than this is a tap. */
const SLOP = 8;
const LONG_MS = 700;
const GLIDE_MS = 50;
const GLIDE_KEEPS = 0.8;
const RING = 34;

type Layers = { sources: [PagePicture | null, PagePicture | null]; top: 0 | 1 };

export function PageView({
	picture,
	size,
	lift,
	onDrawn,
	onTap,
	onScroll,
}: {
	picture: PagePicture | null;
	size: Size;
	/** How far up it goes, so the keyboard does not cover the field. */
	lift: number;
	onDrawn: () => void;
	onTap: (at: Point) => void;
	onScroll: (at: Point, dx: number, dy: number) => void;
}) {
	const { color } = useTheme();
	const [layers, setLayers] = useState<Layers>({ sources: [null, null], top: 0 });
	const [ring, setRing] = useState<Point | null>(null);
	useEffect(() => {
		if (!picture) return;
		setLayers((now) => {
			const under = now.top === 0 ? 1 : 0;
			const sources: Layers["sources"] = [...now.sources];
			sources[under] = picture;
			return { ...now, sources };
		});
	}, [picture]);
	useEffect(() => {
		if (!ring) return;
		const timer = setTimeout(() => setRing(null), 350);
		return () => clearTimeout(timer);
	}, [ring]);

	const ready = (layer: 0 | 1, source: PagePicture) => {
		// A late one for a picture already replaced.
		if (source !== picture) return;
		setLayers((now) => (now.sources[layer] === source ? { ...now, top: layer } : now));
		onDrawn();
	};

	const latest = useRef({ picture, size, lift, onTap, onScroll });
	latest.current = { picture, size, lift, onTap, onScroll };
	const glide = useRef<ReturnType<typeof setInterval> | null>(null);
	const stopGlide = () => {
		if (glide.current) clearInterval(glide.current);
		glide.current = null;
	};
	useEffect(() => stopGlide, []);

	const finger = useMemo(() => {
		let start: { at: Point; page: Point | null; time: number } | null = null;
		let last: Point = { x: 0, y: 0 };
		let scrolling = false;
		let caught = false;
		const onPage = (at: Point): Point | null => {
			const { picture: shown, size: view, lift: up } = latest.current;
			return shown ? pagePoint({ x: at.x, y: at.y + up }, view, shown) : null;
		};
		const scroll = (dx: number, dy: number) => {
			const { picture: shown, size: view } = latest.current;
			if (!start?.page || !shown) return;
			const scale = pageScale(view, shown);
			// The whole drag scrolls what the finger first touched.
			latest.current.onScroll(start.page, -dx / scale, -dy / scale);
		};
		return PanResponder.create({
			onStartShouldSetPanResponder: () => true,
			onMoveShouldSetPanResponder: () => true,
			onPanResponderTerminationRequest: () => false,
			onPanResponderGrant: (event) => {
				const at = { x: event.nativeEvent.locationX, y: event.nativeEvent.locationY };
				caught = glide.current !== null;
				stopGlide();
				start = { at, page: onPage(at), time: Date.now() };
				last = { x: 0, y: 0 };
				scrolling = false;
			},
			onPanResponderMove: (_event, moved) => {
				if (!scrolling && Math.hypot(moved.dx, moved.dy) < SLOP) return;
				scrolling = true;
				scroll(moved.dx - last.x, moved.dy - last.y);
				last = { x: moved.dx, y: moved.dy };
			},
			onPanResponderRelease: (_event, moved) => {
				if (!start) return;
				if (!scrolling) {
					// A touch that stops a glide only stops it.
					if (caught || !start.page || Date.now() - start.time > LONG_MS) return;
					setRing(start.at);
					latest.current.onTap(start.page);
					return;
				}
				let speed = { x: moved.vx * GLIDE_MS, y: moved.vy * GLIDE_MS };
				if (Math.hypot(speed.x, speed.y) < 10) return;
				glide.current = setInterval(() => {
					scroll(speed.x, speed.y);
					speed = { x: speed.x * GLIDE_KEEPS, y: speed.y * GLIDE_KEEPS };
					if (Math.hypot(speed.x, speed.y) < 2) stopGlide();
				}, GLIDE_MS);
			},
		});
	}, []);

	return (
		<View style={styles.view} accessibilityLabel="Página do teste" accessibilityHint="Toque para clicar, arraste para rolar" accessible {...finger.panHandlers}>
			<View style={[StyleSheet.absoluteFill, { transform: [{ translateY: -lift }] }]} pointerEvents="none">
				{([0, 1] as const).map((layer) => {
					const source = layers.sources[layer];
					if (!source) return null;
					const scale = pageScale(size, source);
					return (
						<Image
							key={layer}
							source={{ uri: `data:image/jpeg;base64,${source.data}` }}
							fadeDuration={0}
							onLoad={() => ready(layer, source)}
							onError={() => ready(layer, source)}
							style={{
								position: "absolute",
								top: 0,
								left: (size.width - source.width * scale) / 2,
								width: source.width * scale,
								height: source.height * scale,
								opacity: layers.top === layer ? 1 : 0,
							}}
						/>
					);
				})}
			</View>
			{ring ? (
				<View
					pointerEvents="none"
					style={[
						styles.ring,
						{ left: ring.x - RING / 2, top: ring.y - RING / 2, borderColor: color.waitFill, backgroundColor: alpha(color.waitFill, 0.25) },
					]}
				/>
			) : null}
		</View>
	);
}

const styles = StyleSheet.create({
	view: { flex: 1, overflow: "hidden" },
	ring: { position: "absolute", width: RING, height: RING, borderRadius: RING / 2, borderWidth: 2 },
});
