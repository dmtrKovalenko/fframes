import * as React from "react";
import {
  playbackRate,
  useStudio,
  volumePercent,
  type Playback,
} from "../Studio";
import { Picture } from "./Picture";

interface Props extends Playback {
  children: React.ReactElement<React.SVGProps<SVGSVGElement>>;
}

/** The picture alone, contained in the host's box. No stylesheet or shortcuts. */
export function BareView({ children, ...transport }: Props) {
  const { video, playback, onError } = useStudio();
  React.useLayoutEffect(() => {
    playback.current = {
      ...transport,
      setVolume: value => transport.setVolume(volumePercent(value)),
      setPlaybackRate: value => transport.setPlaybackRate(playbackRate(value)),
    };
    return () => {
      playback.current = null;
    };
  });
  // An empty frame is not an element.
  const picture = React.isValidElement(children)
    ? React.cloneElement(children, {
        viewBox: children.props.viewBox || `0 0 ${video.width} ${video.height}`,
        style: {
          backgroundColor: video.backgroundColor ?? "black",
          fontSynthesis: "none",
          ...children.props.style,
          display: "block",
          width: "100%",
          height: "100%",
        },
      })
    : children;
  return (
    <Picture
      source={children}
      onError={error => {
        transport.pause();
        onError(error);
      }}
    >
      {picture}
    </Picture>
  );
}
