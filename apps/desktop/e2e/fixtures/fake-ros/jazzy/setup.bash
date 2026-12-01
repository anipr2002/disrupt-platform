# Puts this install's ros2 first on the PATH, as sourcing a real ROS does.
export PATH="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/bin:$PATH"
export ROS_DISTRO=jazzy
